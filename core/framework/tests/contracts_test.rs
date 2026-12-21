use framework::{
    ContextPruning, Observer, PendingToolCall, ToolCall, ToolDecision, ToolPolicy, ToolResult,
    TurnMetadata, UsageMetadata,
};

#[derive(Default)]
struct SilentObserver;

impl Observer for SilentObserver {}

#[derive(Default)]
struct RecordingObserver {
    events: Vec<String>,
}

impl Observer for RecordingObserver {
    fn on_text_delta(&mut self, delta: &str) {
        self.events.push(format!("text:{delta}"));
    }

    fn on_reasoning_delta(&mut self, delta: &str) {
        self.events.push(format!("reasoning:{delta}"));
    }

    fn on_tool_call_started(&mut self, call: &PendingToolCall) {
        self.events.push(format!("tool-start:{}:{}", call.index, call.name));
    }

    fn on_tool_call_finished(&mut self, call: &PendingToolCall, result: &ToolResult) {
        self.events.push(format!(
            "tool-finish:{}:{}:{}",
            call.index, result.content, result.is_error
        ));
    }

    fn on_turn_finished(&mut self, metadata: &TurnMetadata) {
        self.events.push(format!(
            "turn-finished:{}",
            metadata.finish_reason.as_deref().unwrap_or("none")
        ));
    }

    fn on_context_pruned(&mut self, pruning: &ContextPruning) {
        self.events
            .push(format!("pruned:{}:{}", pruning.omitted_turns, pruning.omitted_tokens));
    }
}

#[test]
fn observer_default_methods_are_noops() {
    let mut observer = SilentObserver;
    let call = PendingToolCall::new(0, "call_1", "read_file", "{}");
    let result = ToolResult::success("ok");
    let metadata = TurnMetadata::default();
    let pruning = ContextPruning::default();

    observer.on_text_delta("hello");
    observer.on_reasoning_delta("thinking");
    observer.on_tool_call_started(&call);
    observer.on_tool_call_finished(&call, &result);
    observer.on_turn_finished(&metadata);
    observer.on_context_pruned(&pruning);

    let mut boxed: Box<dyn Observer> = Box::new(SilentObserver);
    boxed.on_text_delta("hello");
}

#[test]
fn observer_receives_events_in_call_order() {
    let mut observer = RecordingObserver::default();
    let call = PendingToolCall::new(1, "call_1", "read_file", "{}");
    let result = ToolResult::error("denied");
    let metadata = TurnMetadata {
        finish_reason: Some("tool_calls".to_owned()),
        usage: UsageMetadata::default(),
        ..TurnMetadata::default()
    };
    let pruning = ContextPruning {
        omitted_turns: 2,
        omitted_tokens: 300,
    };

    observer.on_text_delta("hello");
    observer.on_reasoning_delta("thinking");
    observer.on_tool_call_started(&call);
    observer.on_tool_call_finished(&call, &result);
    observer.on_turn_finished(&metadata);
    observer.on_context_pruned(&pruning);

    assert_eq!(
        observer.events,
        vec![
            "text:hello".to_owned(),
            "reasoning:thinking".to_owned(),
            "tool-start:1:read_file".to_owned(),
            "tool-finish:1:denied:true".to_owned(),
            "turn-finished:tool_calls".to_owned(),
            "pruned:2:300".to_owned(),
        ]
    );
}

struct ScriptedPolicy {
    decisions: Vec<ToolDecision>,
    seen: Vec<String>,
}

impl ToolPolicy for ScriptedPolicy {
    fn decide(&mut self, call: &PendingToolCall) -> ToolDecision {
        self.seen.push(call.name.clone());
        self.decisions.remove(0)
    }
}

#[test]
fn policy_decisions_distinguish_allow_and_deny() {
    let allow = ToolDecision::Allow;
    assert!(allow.is_allowed());

    let deny = ToolDecision::deny("not permitted");
    assert_eq!(
        deny,
        ToolDecision::Deny {
            reason: "not permitted".to_owned()
        }
    );
    assert!(!deny.is_allowed());

    let mut policy = ScriptedPolicy {
        decisions: vec![allow, deny],
        seen: Vec::new(),
    };
    let first = PendingToolCall::new(0, "call_1", "read_file", "{}");
    let second = PendingToolCall::new(1, "call_2", "write_file", "{}");
    assert_eq!(policy.decide(&first), ToolDecision::Allow);
    assert_eq!(
        policy.decide(&second),
        ToolDecision::Deny {
            reason: "not permitted".to_owned()
        }
    );
    assert_eq!(policy.seen, vec!["read_file".to_owned(), "write_file".to_owned()]);

    let mut boxed: Box<dyn ToolPolicy> = Box::new(ScriptedPolicy {
        decisions: vec![ToolDecision::Allow],
        seen: Vec::new(),
    });
    assert_eq!(boxed.decide(&first), ToolDecision::Allow);
}

#[test]
fn pending_tool_call_projects_tool_calls() {
    let call = ToolCall::function("call_9", "search", "{\"q\":\"x\"}");
    let pending = PendingToolCall::from_tool_call(2, &call);
    assert_eq!(pending.index, 2);
    assert_eq!(pending.id, "call_9");
    assert_eq!(pending.name, "search");
    assert_eq!(pending.arguments, "{\"q\":\"x\"}");
}
