use crate::policy::PendingToolCall;
use crate::types::{ContextPruning, ToolResult, TurnMetadata};

pub trait Observer {
    fn on_text_delta(&mut self, _delta: &str) {}

    fn on_reasoning_delta(&mut self, _delta: &str) {}

    fn on_tool_call_started(&mut self, _call: &PendingToolCall) {}

    fn on_tool_call_finished(&mut self, _call: &PendingToolCall, _result: &ToolResult) {}

    fn on_turn_finished(&mut self, _metadata: &TurnMetadata) {}

    fn on_context_pruned(&mut self, _pruning: &ContextPruning) {}
}
