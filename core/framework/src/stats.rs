use std::time::Duration;

use framework_core::{ContextPruning, TurnMetadata, UsageMetadata};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TokenTotals {
    pub prompt: u64,
    pub cached: u64,
    pub uncached: u64,
    pub completion: u64,
    pub reasoning: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolAggregate {
    pub name: String,
    pub count: u64,
    pub total: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionStats {
    pub turns: u64,
    pub assistant_steps: u64,
    pub tool_calls: u64,
    pub step_counter: u64,
    pub tokens: TokenTotals,
    pub cost: Option<f64>,
    pub tools: Vec<ToolAggregate>,
}

impl Default for SessionStats {
    fn default() -> Self {
        Self {
            turns: 0,
            assistant_steps: 0,
            tool_calls: 0,
            step_counter: 0,
            tokens: TokenTotals::default(),
            cost: None,
            tools: Vec::new(),
        }
    }
}

impl SessionStats {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin_step(&mut self) -> u64 {
        self.step_counter += 1;
        self.step_counter
    }

    pub fn record_turn(&mut self) {
        self.turns += 1;
    }

    pub fn record_assistant(&mut self, metadata: &TurnMetadata) {
        self.assistant_steps += 1;
        let usage = &metadata.usage;
        self.tokens.prompt = self.tokens.prompt.saturating_add(usage.prompt_tokens);
        self.tokens.cached = self.tokens.cached.saturating_add(usage.cached_tokens);
        self.tokens.uncached = self
            .tokens
            .uncached
            .saturating_add(usage.prompt_tokens.saturating_sub(usage.cached_tokens));
        self.tokens.completion = self
            .tokens
            .completion
            .saturating_add(usage.completion_tokens);
        self.tokens.reasoning = self
            .tokens
            .reasoning
            .saturating_add(usage.reasoning_tokens);
        self.tokens.total = self
            .tokens
            .total
            .saturating_add(effective_total(usage));
        self.cost = add_cost(self.cost, usage.cost);
    }

    pub fn record_tool(&mut self, name: &str, duration: Duration, _ok: bool) {
        self.tool_calls += 1;
        if let Some(entry) = self.tools.iter_mut().find(|entry| entry.name == name) {
            entry.count += 1;
            entry.total = entry.total.saturating_add(duration);
        } else {
            self.tools.push(ToolAggregate {
                name: name.to_owned(),
                count: 1,
                total: duration,
            });
        }
    }
}

fn add_cost(total: Option<f64>, delta: Option<f64>) -> Option<f64> {
    match (total, delta) {
        (None, None) => None,
        (Some(total), None) => Some(total),
        (None, Some(delta)) => Some(delta),
        (Some(total), Some(delta)) => Some(total + delta),
    }
}

fn effective_total(usage: &UsageMetadata) -> u64 {
    if usage.total_tokens > 0 {
        usage.total_tokens
    } else {
        usage
            .prompt_tokens
            .saturating_add(usage.completion_tokens)
    }
}

pub fn format_seconds(duration: Duration) -> String {
    format!("{:.2}", duration.as_secs_f64())
}

pub fn format_wall_clock(duration: Duration) -> String {
    let total = duration.as_secs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

fn format_decimal(value: f64, precision: usize) -> String {
    let rendered = format!("{value:.precision$}");
    if !rendered.contains('.') {
        return rendered;
    }
    let trimmed = rendered.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn format_money(value: f64) -> String {
    format!("${}", format_decimal(value, 4))
}

fn push_optional_field(line: &mut String, key: &str, value: Option<&str>) {
    if let Some(value) = value {
        line.push_str(&format!(" {key}={value}"));
    }
}

pub fn format_assistant_step(step: u64, duration: Duration, metadata: &TurnMetadata) -> String {
    let usage = &metadata.usage;
    let cached = usage.cached_tokens;
    let uncached = usage.prompt_tokens.saturating_sub(cached);
    let total = effective_total(usage);
    let mut line = format!(
        "[stats] assistant step={step} {}s in={} cached={} uncached={} out={} reasoning={} total={}",
        format_seconds(duration),
        usage.prompt_tokens,
        cached,
        uncached,
        usage.completion_tokens,
        usage.reasoning_tokens,
        total
    );
    push_optional_field(&mut line, "finish", metadata.finish_reason.as_deref());
    if let Some(cost) = usage.cost {
        line.push_str(&format!(" cost={}", format_money(cost)));
    }
    push_optional_field(&mut line, "log", metadata.log_id.as_deref());
    push_optional_field(&mut line, "req", metadata.response_id.as_deref());
    line.push('\n');
    line
}

pub fn format_tool_step(step: u64, name: &str, duration: Duration, ok: bool) -> String {
    let status = if ok { "ok" } else { "error" };
    format!(
        "[stats] tool step={step} {name} {}s {status}\n",
        format_seconds(duration)
    )
}

pub fn format_context_pruning(pruning: &ContextPruning) -> Option<String> {
    if pruning.omitted_turns == 0 && pruning.omitted_tokens == 0 {
        return None;
    }
    Some(format!(
        "[stats] context pruned omitted_turns={} omitted_tokens={}\n",
        pruning.omitted_turns, pruning.omitted_tokens
    ))
}

pub fn format_session_summary(stats: &SessionStats, wall: Duration) -> String {
    let tokens = &stats.tokens;
    let mut summary = format!(
        "[stats] summary wall={} turns={} assistant_steps={} tool_calls={} in={} cached={} uncached={} out={} reasoning={} total={}",
        format_wall_clock(wall),
        stats.turns,
        stats.assistant_steps,
        stats.tool_calls,
        tokens.prompt,
        tokens.cached,
        tokens.uncached,
        tokens.completion,
        tokens.reasoning,
        tokens.total,
    );
    if let Some(cost) = stats.cost {
        summary.push_str(&format!(" cost={}", format_money(cost)));
    }
    let mut lines = vec![summary];
    if stats.tools.is_empty() {
        lines.push("[stats] tools none".to_owned());
    } else {
        let rendered = stats
            .tools
            .iter()
            .map(|entry| {
                format!(
                    "{} x{} {}s",
                    entry.name,
                    entry.count,
                    format_seconds(entry.total)
                )
            })
            .collect::<Vec<_>>()
            .join(" · ");
        lines.push(format!("[stats] tools {rendered}"));
    }
    let mut output = lines.join("\n");
    output.push('\n');
    output
}
