use std::fmt;
use std::sync::Arc;

use crate::budget::ContextBudget;
use crate::cancel::CancellationToken;
use crate::config::AgentConfig;
use crate::context::{ContextError, ContextManager};
use crate::error::AgentError;
use crate::history::ConversationHistory;
use crate::observer::Observer;
use crate::parallel::{ParallelJob, execute_parallel_jobs, execute_tool_guarded};
use crate::policy::{PendingToolCall, ToolDecision, ToolPolicy};
use crate::prompt::{
    ExactPromptCounter, PromptError, PromptInput, PromptTokenCounter, prompt_renderer_for_family,
};
use crate::tokenizer::{
    TokenCounter, TokenCounterConfig, infer_model_family,
};
use crate::tools::ToolRegistry;
use crate::transport::HttpClient;
use crate::types::{
    ChatMessage, ContextPruning, SyntheticEvent, ToolCall, ToolDefinition, ToolResult, TurnOutcome,
    UsageMetadata,
};
use crate::wire::{ChatRequestInput, SESSION_HEADER, build_chat_request, build_headers, new_session_id};

pub const DEFAULT_MAX_TOOL_ROUNDS: usize = 16;

pub fn default_max_parallel_tools() -> usize {
    std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1)
}

pub fn validate_initial_context(
    config: &AgentConfig,
    budget: &ContextBudget,
    registry: &ToolRegistry,
    initial_context: &str,
) -> Result<(), AgentError> {
    config.validate()?;
    budget.validate().map_err(AgentError::from)?;
    let prompt_counter = resolve_prompt_counter(config, None)?;
    let context_manager =
        ContextManager::new(budget.clone(), prompt_counter).map_err(AgentError::from)?;
    let tool_definitions = collect_tool_definitions(registry);
    let system_prompt = (!config.system_prompt.is_empty())
        .then_some(config.system_prompt.as_str());
    let initial_context = (!initial_context.is_empty()).then_some(initial_context);
    context_manager
        .validate_initial_context(
            system_prompt,
            initial_context,
            &tool_definitions,
            &config.template,
        )
        .map_err(|error| AgentError::config(error.to_string()))
}

struct ScheduledCall {
    pending: PendingToolCall,
    decision: ToolDecision,
    parallel_safe: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TurnReport {
    pub outcome: TurnOutcome,
    pub usage: UsageMetadata,
    pub model_requests: usize,
    pub tool_rounds: usize,
    pub tool_calls_handled: usize,
    pub pruning: ContextPruning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepNotification {
    event: SyntheticEvent,
    ack_id: String,
}

impl StepNotification {
    pub fn new(event: SyntheticEvent, ack_id: impl Into<String>) -> Self {
        Self {
            event,
            ack_id: ack_id.into(),
        }
    }

    pub fn event(&self) -> &SyntheticEvent {
        &self.event
    }

    pub fn ack_id(&self) -> &str {
        &self.ack_id
    }
}

pub trait StepNotificationSource {
    fn poll_notifications(&mut self) -> Result<Vec<StepNotification>, String>;

    fn acknowledge_notification(&mut self, ack_id: &str) -> Result<(), String>;
}

struct NoopObserver;

impl Observer for NoopObserver {}

struct ConservativePromptCounter {
    token_counter: Arc<dyn TokenCounter>,
}

impl ConservativePromptCounter {
    fn new(token_counter: Arc<dyn TokenCounter>) -> Self {
        Self { token_counter }
    }
}

impl PromptTokenCounter for ConservativePromptCounter {
    fn count_prompt_tokens(&self, input: &PromptInput) -> Result<usize, PromptError> {
        let mut rendered = String::new();
        if let Some(system_prompt) = &input.system_prompt {
            rendered.push_str(system_prompt);
            rendered.push('\n');
        }
        for tool in &input.tools {
            rendered.push_str(&tool.to_wire_json().to_string());
            rendered.push('\n');
        }
        for message in &input.messages {
            rendered.push_str(&message.to_wire_json().to_string());
            rendered.push('\n');
        }
        Ok(self.token_counter.count_tokens(&rendered))
    }
}

pub struct AgentBuilder {
    config: AgentConfig,
    budget: ContextBudget,
    registry: ToolRegistry,
    token_counter: Option<Arc<dyn TokenCounter>>,
    cancellation: CancellationToken,
    observer: Option<Box<dyn Observer>>,
    policy: Option<Box<dyn ToolPolicy>>,
    step_notifications: Option<Box<dyn StepNotificationSource>>,
    max_tool_rounds: usize,
    max_parallel_tools: usize,
    session_header: Option<(String, String)>,
}

impl AgentBuilder {
    pub fn with_registry(mut self, registry: ToolRegistry) -> Self {
        self.registry = registry;
        self
    }

    pub fn with_token_counter(mut self, token_counter: Arc<dyn TokenCounter>) -> Self {
        self.token_counter = Some(token_counter);
        self
    }

    pub fn with_cancellation_token(mut self, cancellation: CancellationToken) -> Self {
        self.cancellation = cancellation;
        self
    }

    pub fn with_observer(mut self, observer: impl Observer + 'static) -> Self {
        self.observer = Some(Box::new(observer));
        self
    }

    pub fn with_policy(mut self, policy: impl ToolPolicy + 'static) -> Self {
        self.policy = Some(Box::new(policy));
        self
    }

    pub fn with_step_notifications(
        mut self,
        source: impl StepNotificationSource + 'static,
    ) -> Self {
        self.step_notifications = Some(Box::new(source));
        self
    }

    pub fn with_max_tool_rounds(mut self, max_tool_rounds: usize) -> Self {
        self.max_tool_rounds = max_tool_rounds;
        self
    }

    pub fn with_max_parallel_tools(mut self, max_parallel_tools: usize) -> Self {
        self.max_parallel_tools = max_parallel_tools;
        self
    }

    pub fn with_session_header(
        mut self,
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        self.session_header = Some((name.into(), value.into()));
        self
    }

    pub fn build(self) -> Result<Agent, AgentError> {
        self.config.validate()?;
        self.budget.validate().map_err(AgentError::from)?;
        if self.max_tool_rounds == 0 {
            return Err(AgentError::config(
                "max_tool_rounds must be greater than zero",
            ));
        }
        if self.max_parallel_tools == 0 {
            return Err(AgentError::config(
                "max_parallel_tools must be greater than zero",
            ));
        }
        let session_header = match self.session_header {
            Some(header) => header,
            None => (SESSION_HEADER.to_owned(), new_session_id()?),
        };
        let session_validation = Some((session_header.0.as_str(), session_header.1.as_str()));
        build_headers(&self.config.endpoint, session_validation)?;
        let prompt_counter = resolve_prompt_counter(&self.config, self.token_counter)?;
        let history =
            ConversationHistory::with_max_tool_output_bytes(self.budget.max_tool_output_bytes)
                .map_err(AgentError::from)?;
        let context_manager = ContextManager::new(self.budget.clone(), prompt_counter)
            .map_err(AgentError::from)?;
        let tool_definitions = collect_tool_definitions(&self.registry);
        let system_prompt = (!self.config.system_prompt.is_empty())
            .then_some(self.config.system_prompt.as_str());
        let initial_context = (!self.config.initial_context.is_empty())
            .then_some(self.config.initial_context.as_str());
        context_manager
            .validate_initial_context(
                system_prompt,
                initial_context,
                &tool_definitions,
                &self.config.template,
            )
            .map_err(|error| AgentError::config(error.to_string()))?;
        let client = HttpClient::new()?;
        let policy = self
            .policy
            .ok_or_else(|| AgentError::config("tool policy is required"))?;
        let observer = self
            .observer
            .unwrap_or_else(|| Box::new(NoopObserver));
        Ok(Agent {
            config: self.config,
            client,
            registry: self.registry,
            tool_definitions,
            history,
            context_manager,
            cancellation: self.cancellation,
            observer,
            policy,
            step_notifications: self.step_notifications,
            delivered_notifications: Vec::new(),
            max_tool_rounds: self.max_tool_rounds,
            max_parallel_tools: self.max_parallel_tools,
            session_header: Some(session_header),
            usage: UsageMetadata::default(),
            completed_turns: 0,
        })
    }
}

enum TurnPrompt {
    User(String),
    Synthetic(SyntheticEvent),
    Notifications,
}

pub struct Agent {
    config: AgentConfig,
    client: HttpClient,
    registry: ToolRegistry,
    tool_definitions: Vec<ToolDefinition>,
    history: ConversationHistory,
    context_manager: ContextManager,
    cancellation: CancellationToken,
    observer: Box<dyn Observer>,
    policy: Box<dyn ToolPolicy>,
    step_notifications: Option<Box<dyn StepNotificationSource>>,
    delivered_notifications: Vec<StepNotification>,
    max_tool_rounds: usize,
    max_parallel_tools: usize,
    session_header: Option<(String, String)>,
    usage: UsageMetadata,
    completed_turns: usize,
}

impl fmt::Debug for Agent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Agent")
            .field("config", &self.config)
            .field("budget", self.context_manager.budget())
            .field("tool_definitions", &self.tool_definitions.len())
            .field("turn_count", &self.history.turn_count())
            .field("cancelled", &self.cancellation.is_cancelled())
            .field("max_tool_rounds", &self.max_tool_rounds)
            .field("max_parallel_tools", &self.max_parallel_tools)
            .field("completed_turns", &self.completed_turns)
            .field("usage", &self.usage)
            .finish_non_exhaustive()
    }
}

impl Agent {
    pub fn builder(config: AgentConfig, budget: ContextBudget) -> AgentBuilder {
        AgentBuilder {
            config,
            budget,
            registry: ToolRegistry::new(),
            token_counter: None,
            cancellation: CancellationToken::new(),
            observer: None,
            policy: None,
            step_notifications: None,
            max_tool_rounds: DEFAULT_MAX_TOOL_ROUNDS,
            max_parallel_tools: default_max_parallel_tools(),
            session_header: None,
        }
    }

    pub fn config(&self) -> &AgentConfig {
        &self.config
    }

    pub fn budget(&self) -> &ContextBudget {
        self.context_manager.budget()
    }

    pub fn registry(&self) -> &ToolRegistry {
        &self.registry
    }

    pub fn tool_definitions(&self) -> &[ToolDefinition] {
        &self.tool_definitions
    }

    pub fn history(&self) -> &ConversationHistory {
        &self.history
    }

    pub fn usage(&self) -> &UsageMetadata {
        &self.usage
    }

    pub fn completed_turns(&self) -> usize {
        self.completed_turns
    }

    pub fn max_tool_rounds(&self) -> usize {
        self.max_tool_rounds
    }

    pub fn max_parallel_tools(&self) -> usize {
        self.max_parallel_tools
    }

    pub fn cancellation_token(&self) -> &CancellationToken {
        &self.cancellation
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    pub fn run_turn(&mut self, user_content: impl Into<String>) -> Result<TurnReport, AgentError> {
        self.run_prompt(TurnPrompt::User(user_content.into()))
    }

    pub fn run_synthetic_turn(
        &mut self,
        event: SyntheticEvent,
    ) -> Result<TurnReport, AgentError> {
        self.run_prompt(TurnPrompt::Synthetic(event))
    }

    pub fn run_notification_turn(&mut self) -> Result<TurnReport, AgentError> {
        self.run_prompt(TurnPrompt::Notifications)
    }

    fn run_prompt(&mut self, prompt: TurnPrompt) -> Result<TurnReport, AgentError> {
        if self.cancellation.is_cancelled() {
            return Err(AgentError::cancelled());
        }
        let history_snapshot = self.history.clone();
        let mut injected_this_turn = Vec::new();
        match self.run_prompt_inner(prompt, &mut injected_this_turn) {
            Ok(report) => {
                self.completed_turns += 1;
                Ok(report)
            }
            Err(error) => {
                self.history = history_snapshot;
                for event in injected_this_turn {
                    self.history.append_synthetic(event)?;
                }
                Err(error)
            }
        }
    }

    fn poll_notifications(&mut self) -> Result<Vec<StepNotification>, AgentError> {
        let Some(source) = self.step_notifications.as_mut() else {
            return Ok(Vec::new());
        };
        let batch = source
            .poll_notifications()
            .map_err(AgentError::external_message)?;
        let mut accepted = Vec::new();
        for notification in batch {
            if self
                .delivered_notifications
                .iter()
                .any(|delivered| delivered.ack_id() == notification.ack_id())
            {
                continue;
            }
            if accepted
                .iter()
                .any(|queued: &StepNotification| queued.ack_id() == notification.ack_id())
            {
                continue;
            }
            accepted.push(notification);
        }
        Ok(accepted)
    }

    fn acknowledge_included_notifications(
        &mut self,
        messages: &[ChatMessage],
    ) -> Result<(), AgentError> {
        let included: Vec<usize> = self
            .delivered_notifications
            .iter()
            .enumerate()
            .filter(|(_, notification)| {
                messages.iter().any(|message| match message {
                    ChatMessage::SyntheticEvent { event } => event == notification.event(),
                    _ => false,
                })
            })
            .map(|(index, _)| index)
            .collect();
        let mut acknowledged = Vec::new();
        let mut first_error = None;
        for index in included {
            let ack_id = self.delivered_notifications[index].ack_id().to_owned();
            let result = match self.step_notifications.as_mut() {
                Some(source) => source.acknowledge_notification(&ack_id),
                None => Ok(()),
            };
            match result {
                Ok(()) => acknowledged.push(index),
                Err(message) => {
                    if first_error.is_none() {
                        first_error = Some(message);
                    }
                }
            }
        }
        for index in acknowledged.into_iter().rev() {
            self.delivered_notifications.remove(index);
        }
        match first_error {
            Some(message) => Err(AgentError::acknowledge(message)),
            None => Ok(()),
        }
    }

    fn run_prompt_inner(
        &mut self,
        prompt: TurnPrompt,
        injected_this_turn: &mut Vec<SyntheticEvent>,
    ) -> Result<TurnReport, AgentError> {
        let mut notifications_turn = matches!(prompt, TurnPrompt::Notifications);
        match prompt {
            TurnPrompt::User(content) => self.history.append_user(content)?,
            TurnPrompt::Synthetic(event) => self.history.append_synthetic(event)?,
            TurnPrompt::Notifications => {}
        }
        let system_prompt = (!self.config.system_prompt.is_empty())
            .then(|| self.config.system_prompt.clone());
        let initial_context = (!self.config.initial_context.is_empty())
            .then(|| self.config.initial_context.clone());
        let mut model_requests = 0usize;
        let mut tool_rounds = 0usize;
        let mut tool_calls_handled = 0usize;
        let mut turn_usage = UsageMetadata::default();
        loop {
            let batch = self.poll_notifications()?;
            if notifications_turn && batch.is_empty() {
                return Err(AgentError::external_message(
                    "notification turn started without pending notifications",
                ));
            }
            if !batch.is_empty() {
                for notification in &batch {
                    self.observer.on_notification(notification.event());
                }
                self.delivered_notifications.extend(batch.iter().cloned());
                let mut injections = batch.as_slice();
                if notifications_turn {
                    let first = &batch[0];
                    self.history.append_synthetic(first.event().clone())?;
                    injected_this_turn.push(first.event().clone());
                    injections = &batch[1..];
                    notifications_turn = false;
                }
                for notification in injections {
                    self.history
                        .inject_synthetic(notification.event().clone())?;
                    injected_this_turn.push(notification.event().clone());
                }
            }
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
            let projection = self.context_manager.project_with_initial_context(
                &self.history,
                system_prompt.as_deref(),
                initial_context.as_deref(),
                &self.tool_definitions,
                &self.config.template,
            )?;
            self.observer.on_context_pruned(&projection.pruning);
            let session_header = self
                .session_header
                .as_ref()
                .map(|(name, value)| (name.as_str(), value.as_str()));
            let request = build_chat_request(ChatRequestInput {
                endpoint: &self.config.endpoint,
                options: &self.config.model,
                system_prompt: system_prompt.as_deref(),
                messages: &projection.input.messages,
                tools: &projection.input.tools,
                session_header,
            })?;
            let outcome = self.client.stream_chat(
                &request,
                &self.config.endpoint,
                &self.cancellation,
                self.observer.as_mut(),
            )?;
            model_requests += 1;
            add_usage(&mut self.usage, &outcome.metadata.usage);
            add_usage(&mut turn_usage, &outcome.metadata.usage);
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
            let has_tool_calls = !outcome.message.tool_calls.is_empty();
            if has_tool_calls && tool_rounds >= self.max_tool_rounds {
                return Err(AgentError::protocol(format!(
                    "maximum tool rounds ({}) exceeded",
                    self.max_tool_rounds
                )));
            }
            self.history.append_assistant(&outcome.message)?;
            self.observer.on_turn_finished(&outcome.metadata);
            self.acknowledge_included_notifications(&projection.input.messages)?;
            if !has_tool_calls {
                return Ok(TurnReport {
                    outcome,
                    usage: turn_usage,
                    model_requests,
                    tool_rounds,
                    tool_calls_handled,
                    pruning: projection.pruning.clone(),
                });
            }
            tool_rounds += 1;
            let has_parallel_safe = outcome.message.tool_calls.iter().any(|call| {
                self.registry
                    .get(&call.function.name)
                    .is_some_and(|tool| tool.parallel_safe())
            });
            if has_parallel_safe {
                self.execute_parallel_round(
                    &outcome.message.tool_calls,
                    &mut tool_calls_handled,
                )?;
            } else {
                self.execute_sequential_round(
                    &outcome.message.tool_calls,
                    &mut tool_calls_handled,
                )?;
            }
        }
    }

    fn execute_sequential_round(
        &mut self,
        tool_calls: &[ToolCall],
        tool_calls_handled: &mut usize,
    ) -> Result<(), AgentError> {
        for (index, call) in tool_calls.iter().enumerate() {
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
            let pending = PendingToolCall::from_tool_call(index, call);
            let decision = self.policy.decide(&pending);
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
            self.observer.on_tool_call_started(&pending);
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
            let result = match decision {
                ToolDecision::Allow => execute_tool_guarded(
                    &self.registry,
                    &call.function.name,
                    &call.function.arguments,
                    &self.cancellation,
                ),
                ToolDecision::Deny { reason } => {
                    ToolResult::error(format!("tool call denied: {reason}"))
                }
            };
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
            self.record_tool_result(&pending, result, tool_calls_handled)?;
        }
        Ok(())
    }

    fn execute_parallel_round(
        &mut self,
        tool_calls: &[ToolCall],
        tool_calls_handled: &mut usize,
    ) -> Result<(), AgentError> {
        let mut scheduled = Vec::with_capacity(tool_calls.len());
        for (index, call) in tool_calls.iter().enumerate() {
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
            let pending = PendingToolCall::from_tool_call(index, call);
            let decision = self.policy.decide(&pending);
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
            self.observer.on_tool_call_started(&pending);
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
            let parallel_safe = matches!(decision, ToolDecision::Allow)
                && self
                    .registry
                    .get(&call.function.name)
                    .is_some_and(|tool| tool.parallel_safe());
            scheduled.push(ScheduledCall {
                pending,
                decision,
                parallel_safe,
            });
        }
        for entry in &scheduled {
            if entry.parallel_safe {
                continue;
            }
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
            let result = match &entry.decision {
                ToolDecision::Allow => execute_tool_guarded(
                    &self.registry,
                    &entry.pending.name,
                    &entry.pending.arguments,
                    &self.cancellation,
                ),
                ToolDecision::Deny { reason } => {
                    ToolResult::error(format!("tool call denied: {reason}"))
                }
            };
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
            self.record_tool_result(&entry.pending, result, tool_calls_handled)?;
            if self.cancellation.is_cancelled() {
                return Err(AgentError::cancelled());
            }
        }
        let jobs: Vec<ParallelJob> = scheduled
            .iter()
            .filter(|entry| entry.parallel_safe)
            .map(|entry| {
                ParallelJob::new(
                    entry.pending.index,
                    entry.pending.name.clone(),
                    entry.pending.arguments.clone(),
                )
            })
            .collect();
        if jobs.is_empty() {
            return Ok(());
        }
        if self.cancellation.is_cancelled() {
            return Err(AgentError::cancelled());
        }
        let max_parallel_tools = self.max_parallel_tools;
        let cancellation = self.cancellation.clone();
        let registry = &self.registry;
        let history = &mut self.history;
        let observer = &mut self.observer;
        let scheduled_ref = &scheduled;
        execute_parallel_jobs(
            registry,
            &jobs,
            max_parallel_tools,
            &cancellation,
            &mut |call_index, result| {
                if cancellation.is_cancelled() {
                    return Err(AgentError::cancelled());
                }
                let entry = &scheduled_ref[call_index];
                let is_error = result.is_error;
                let stored_content = history
                    .append_tool_result(&entry.pending.id, result.content)
                    .map_err(AgentError::from)?;
                *tool_calls_handled += 1;
                let observer_result = ToolResult {
                    content: stored_content,
                    is_error,
                };
                observer.on_tool_call_finished(&entry.pending, &observer_result);
                Ok(())
            },
        )
    }

    fn record_tool_result(
        &mut self,
        pending: &PendingToolCall,
        result: ToolResult,
        tool_calls_handled: &mut usize,
    ) -> Result<(), AgentError> {
        let is_error = result.is_error;
        let stored_content = self
            .history
            .append_tool_result(&pending.id, result.content)?;
        *tool_calls_handled += 1;
        let observer_result = ToolResult {
            content: stored_content,
            is_error,
        };
        self.observer.on_tool_call_finished(pending, &observer_result);
        Ok(())
    }
}

fn resolve_prompt_counter(
    config: &AgentConfig,
    custom_counter: Option<Arc<dyn TokenCounter>>,
) -> Result<Arc<dyn PromptTokenCounter>, AgentError> {
    let token_counter_config = match custom_counter {
        Some(counter) => TokenCounterConfig::with_custom_override(counter),
        None => TokenCounterConfig::new(),
    };
    let token_counter = token_counter_config
        .resolve(&config.model.model)
        .map_err(|error| prompt_error_to_agent_error(PromptError::from(error)))?;
    match infer_model_family(&config.model.model) {
        Some(family) => {
            let renderer = prompt_renderer_for_family(family)
                .map_err(prompt_error_to_agent_error)?;
            Ok(Arc::new(ExactPromptCounter::new(renderer, token_counter)))
        }
        None => Ok(Arc::new(ConservativePromptCounter::new(token_counter))),
    }
}

fn prompt_error_to_agent_error(error: PromptError) -> AgentError {
    AgentError::from(ContextError::from(error))
}

fn collect_tool_definitions(registry: &ToolRegistry) -> Vec<ToolDefinition> {
    registry
        .names()
        .into_iter()
        .filter_map(|name| registry.get(name))
        .map(|tool| ToolDefinition::new(tool.name(), tool.description(), tool.parameters()))
        .collect()
}

fn add_usage(total: &mut UsageMetadata, delta: &UsageMetadata) {
    total.prompt_tokens = total.prompt_tokens.saturating_add(delta.prompt_tokens);
    total.completion_tokens = total.completion_tokens.saturating_add(delta.completion_tokens);
    total.total_tokens = total.total_tokens.saturating_add(delta.total_tokens);
    total.cached_tokens = total.cached_tokens.saturating_add(delta.cached_tokens);
    total.cache_write_tokens = total
        .cache_write_tokens
        .saturating_add(delta.cache_write_tokens);
    total.reasoning_tokens = total.reasoning_tokens.saturating_add(delta.reasoning_tokens);
    total.cost = match (total.cost, delta.cost) {
        (None, None) => None,
        (Some(left), None) => Some(left),
        (None, Some(right)) => Some(right),
        (Some(left), Some(right)) => Some(left + right),
    };
}
