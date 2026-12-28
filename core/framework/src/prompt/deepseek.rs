use serde_json::{Map, Value};

use crate::config::TemplateOptions;
use crate::prompt::serialize::{write_json_string, write_json_value};
use crate::prompt::sha256::sha256_hex;
use crate::prompt::types::{PromptError, PromptInput, PromptRenderer};
use crate::tokenizer::deepseek_chat_template;
use crate::types::{ChatMessage, ToolCall, ToolDefinition};

pub const DEEPSEEK_CHAT_TEMPLATE_SHA256: &str =
    "d959d804d5101b79a49b6ff1bf3c54cd5affa9a5a78c503d925f3090040b31c3";

const IMAGE_TOKEN: &str = "<｜deepseek_image｜>";
const DSML: &str = "｜DSML｜";
const BOS: &str = "<｜begin▁of▁sentence｜>";
const SYSTEM_TOKEN: &str = "<｜System｜>";
const USER_TOKEN: &str = "<｜User｜>";
const ASSISTANT_TOKEN: &str = "<｜Assistant｜>";
const END_TOKEN: &str = "<｜end▁of▁sentence｜>";
const THINK_OPEN: &str = "<think>";
const THINK_CLOSE: &str = "</think>";
const TOOLS_PREAMBLE: &str = "## Tools\n\nYou have access to a set of tools to help answer the user's question. You can invoke tools by writing a \"<｜DSML｜ calls>\" block like the following:\n\n<｜DSML｜ calls>\n<｜DSML｜ invoke name=\"$TOOL_NAME\">\n<｜DSML｜ parameter name=\"$PARAMETER_NAME\" string=\"true|false\">$PARAMETER_VALUE</｜DSML｜ parameter>\n...\n</｜DSML｜ invoke>\n<｜DSML｜ invoke name=\"$TOOL_NAME2\">\n...\n</｜DSML｜ invoke>\n</｜DSML｜ calls>\n\nString parameters should be specified as is and set `string=\"true\"`. For all other types (numbers, booleans, arrays, objects), pass the value in JSON format and set `string=\"false\"`.\n\nIf thinking_mode is enabled (triggered by <think>), you MUST output your complete reasoning inside <think>...</think> BEFORE any tool calls or final response.\n\nOtherwise, output directly after </think> with tool calls or final response.\n\n### Available Tool Schemas\n\n";
const TOOLS_SUFFIX: &str =
    "\n\nYou MUST strictly follow the above defined tool name and parameter schemas to invoke tool calls.\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeepSeekThinkingMode {
    Chat,
    Thinking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeepSeekTemplateOptions {
    pub thinking_mode: DeepSeekThinkingMode,
    pub drop_thinking: bool,
    pub reasoning_budget: u32,
    pub add_generation_prompt: bool,
}

impl Default for DeepSeekTemplateOptions {
    fn default() -> Self {
        Self {
            thinking_mode: DeepSeekThinkingMode::Thinking,
            drop_thinking: true,
            reasoning_budget: 75,
            add_generation_prompt: true,
        }
    }
}

impl DeepSeekTemplateOptions {
    pub fn from_template_options(options: &TemplateOptions) -> Result<Self, PromptError> {
        if !options.add_generation_prompt {
            return Err(PromptError::unsupported_option(
                "add_generation_prompt",
                "exact prompt accounting requires add_generation_prompt=true",
            ));
        }
        let thinking_mode = match options.enable_thinking {
            Some(false) => DeepSeekThinkingMode::Chat,
            _ => DeepSeekThinkingMode::Thinking,
        };
        let reasoning_budget = match &options.reasoning_effort {
            None => 75,
            Some(effort) => reasoning_effort_budget(effort)?,
        };
        Ok(Self {
            thinking_mode,
            drop_thinking: options.drop_thinking.unwrap_or(true),
            reasoning_budget,
            add_generation_prompt: true,
        })
    }
}

fn reasoning_effort_budget(effort: &str) -> Result<u32, PromptError> {
    match effort {
        "low" => return Ok(50),
        "medium" => return Ok(62),
        "high" => return Ok(75),
        "max" => return Ok(100),
        _ => {}
    }
    let is_digits = !effort.is_empty() && effort.chars().all(|character| character.is_ascii_digit());
    if is_digits {
        if let Ok(value) = effort.parse::<u32>() {
            if (1..=100).contains(&value) {
                return Ok(value);
            }
        }
    }
    Err(PromptError::unsupported_option(
        "reasoning_effort",
        format!(
            "Invalid reasoning effort: {effort}, should be int within [1,100] or one of \"low\", \"medium\", \"high\", \"max\""
        ),
    ))
}

pub fn verify_deepseek_template() -> Result<(), PromptError> {
    let template = deepseek_chat_template().map_err(|error| PromptError::TemplateAsset {
        template: "DeepSeek-V4.1-Flash",
        message: error.to_string(),
    })?;
    let actual = sha256_hex(template);
    if actual != DEEPSEEK_CHAT_TEMPLATE_SHA256 {
        return Err(PromptError::TemplateIntegrity {
            template: "DeepSeek-V4.1-Flash",
            expected: DEEPSEEK_CHAT_TEMPLATE_SHA256.to_owned(),
            actual,
        });
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub struct DeepSeekRenderer {
    _private: (),
}

impl DeepSeekRenderer {
    pub fn new() -> Result<Self, PromptError> {
        verify_deepseek_template()?;
        Ok(Self { _private: () })
    }
}

#[derive(Debug, Clone)]
enum UserBlock {
    Text(String),
    ToolResult {
        tool_call_id: String,
        content: String,
    },
}

#[derive(Debug, Clone)]
struct RenderToolCall {
    id: String,
    name: String,
    arguments: Map<String, Value>,
}

#[derive(Debug)]
enum MergedMessage {
    System {
        content: String,
        has_tools: bool,
    },
    User {
        blocks: Vec<UserBlock>,
    },
    Assistant {
        content: Option<String>,
        reasoning_content: Option<String>,
        tool_calls: Vec<RenderToolCall>,
    },
}

impl PromptRenderer for DeepSeekRenderer {
    fn render(&self, input: &PromptInput) -> Result<String, PromptError> {
        let options = DeepSeekTemplateOptions::from_template_options(&input.template)?;
        let messages = build_messages(input)?;
        let has_tools = messages
            .iter()
            .any(|message| matches!(message, MergedMessage::System { has_tools: true, .. }));
        let effective_drop = options.drop_thinking && !has_tools;
        let thinking = options.thinking_mode == DeepSeekThinkingMode::Thinking;
        let last_user = messages
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, message)| match message {
                MergedMessage::User { .. } => Some(index as isize),
                MergedMessage::System { .. } if index > 0 => Some(index as isize),
                _ => None,
            })
            .unwrap_or(-1);

        let mut output = String::new();
        output.push_str(BOS);

        for (index, message) in messages.iter().enumerate() {
            let index_isize = index as isize;
            if index == 0 {
                if thinking || matches!(message, MergedMessage::System { .. }) {
                    output.push_str(SYSTEM_TOKEN);
                }
                if thinking {
                    output.push_str(&format!(
                        "Reasoning Effort: {} (range 1-100, the higher the value, the more thorough the reasoning)\n\n",
                        options.reasoning_budget
                    ));
                }
            }

            match message {
                MergedMessage::System {
                    content,
                    has_tools,
                } => {
                    if index > 0 {
                        output.push_str(SYSTEM_TOKEN);
                    }
                    output.push_str(content);
                    if *has_tools {
                        output.push_str("\n\n");
                        output.push_str(&render_tools(&input.tools)?);
                    }
                }
                MergedMessage::User { blocks } => {
                    output.push_str(USER_TOKEN);
                    let mut parts = Vec::with_capacity(blocks.len());
                    for block in blocks {
                        match block {
                            UserBlock::Text(text) => parts.push(text.clone()),
                            UserBlock::ToolResult { content, .. } => {
                                parts.push(format!("<tool_result>{content}</tool_result>"))
                            }
                        }
                    }
                    output.push_str(&parts.join("\n\n"));
                }
                MergedMessage::Assistant {
                    content,
                    reasoning_content,
                    tool_calls,
                } => {
                    if thinking && (!effective_drop || index_isize > last_user) {
                        output.push_str(reasoning_content.as_deref().unwrap_or(""));
                        output.push_str(THINK_CLOSE);
                    }
                    output.push_str(content.as_deref().unwrap_or(""));
                    if !tool_calls.is_empty() {
                        let mut lines = Vec::with_capacity(tool_calls.len());
                        for tool_call in tool_calls {
                            let mut params = Vec::with_capacity(tool_call.arguments.len());
                            for (key, value) in &tool_call.arguments {
                                let is_string = matches!(value, Value::String(_));
                                let rendered_value = match value {
                                    Value::String(text) => text.clone(),
                                    other => tojson(other),
                                };
                                params.push(format!(
                                    "<{DSML} parameter name=\"{key}\" string=\"{}\">{rendered_value}</{DSML} parameter>",
                                    if is_string { "true" } else { "false" }
                                ));
                            }
                            lines.push(format!(
                                "<{DSML} invoke name=\"{}\">\n{}\n</{DSML} invoke>",
                                tool_call.name,
                                params.join("\n")
                            ));
                        }
                        output.push_str(&format!(
                            "\n\n<{DSML} calls>\n{}\n</{DSML} calls>",
                            lines.join("\n")
                        ));
                    }
                    output.push_str(END_TOKEN);
                }
            }

            let next_is_assistant = index + 1 < messages.len()
                && matches!(messages[index + 1], MergedMessage::Assistant { .. });
            if index + 1 == messages.len() || next_is_assistant {
                let is_user_turn = matches!(message, MergedMessage::User { .. })
                    || (matches!(message, MergedMessage::System { .. }) && index > 0);
                if is_user_turn && options.add_generation_prompt {
                    output.push_str(ASSISTANT_TOKEN);
                    if thinking && (!effective_drop || index_isize >= last_user) {
                        output.push_str(THINK_OPEN);
                    } else {
                        output.push_str(THINK_CLOSE);
                    }
                }
            }
        }
        Ok(output)
    }
}

fn build_messages(input: &PromptInput) -> Result<Vec<MergedMessage>, PromptError> {
    let mut merged = Vec::new();
    if let Some(system_prompt) = &input.system_prompt {
        reject_image_placeholder(0, "system prompt content", system_prompt)?;
        merged.push(MergedMessage::System {
            content: system_prompt.clone(),
            has_tools: false,
        });
    }
    for (index, message) in input.messages.iter().enumerate() {
        match message {
            ChatMessage::System { .. } => {
                return Err(PromptError::unsupported_role(index, "system"));
            }
            ChatMessage::User { content } => {
                reject_image_placeholder(index, "content", content)?;
                let block = UserBlock::Text(content.clone());
                match merged.last_mut() {
                    Some(MergedMessage::User { blocks }) => blocks.push(block),
                    _ => merged.push(MergedMessage::User { blocks: vec![block] }),
                }
            }
            ChatMessage::SyntheticEvent { event } => {
                let content = event.rendered_content();
                reject_image_placeholder(index, "content", &content)?;
                let block = UserBlock::Text(content);
                match merged.last_mut() {
                    Some(MergedMessage::User { blocks }) => blocks.push(block),
                    _ => merged.push(MergedMessage::User { blocks: vec![block] }),
                }
            }
            ChatMessage::Tool {
                tool_call_id,
                content,
            } => {
                reject_image_placeholder(index, "content", content)?;
                let block = UserBlock::ToolResult {
                    tool_call_id: tool_call_id.clone(),
                    content: content.clone(),
                };
                match merged.last_mut() {
                    Some(MergedMessage::User { blocks }) => blocks.push(block),
                    _ => merged.push(MergedMessage::User { blocks: vec![block] }),
                }
            }
            ChatMessage::Assistant {
                content,
                reasoning_content,
                tool_calls,
            } => {
                if let Some(content) = content {
                    reject_image_placeholder(index, "content", content)?;
                }
                if let Some(reasoning_content) = reasoning_content {
                    reject_image_placeholder(index, "reasoning_content", reasoning_content)?;
                }
                let mut rendered_calls = Vec::with_capacity(tool_calls.len());
                for (call_index, tool_call) in tool_calls.iter().enumerate() {
                    rendered_calls.push(build_tool_call(index, call_index, tool_call)?);
                }
                merged.push(MergedMessage::Assistant {
                    content: content.clone(),
                    reasoning_content: reasoning_content.clone(),
                    tool_calls: rendered_calls,
                });
            }
        }
    }
    if merged.is_empty() {
        return Err(PromptError::MissingMessages);
    }
    if !input.tools.is_empty() {
        match merged.first_mut() {
            Some(MergedMessage::System { has_tools, .. }) => *has_tools = true,
            _ => merged.insert(
                0,
                MergedMessage::System {
                    content: String::new(),
                    has_tools: true,
                },
            ),
        }
    }
    reorder_tool_results(&mut merged);
    Ok(merged)
}

fn reject_image_placeholder(
    index: usize,
    field: &str,
    text: &str,
) -> Result<(), PromptError> {
    if text.contains(IMAGE_TOKEN) {
        return Err(PromptError::unsupported_message(
            index,
            format!(
                "{field} contains image special token {IMAGE_TOKEN}; images must be separate content blocks"
            ),
        ));
    }
    Ok(())
}

fn build_tool_call(
    message_index: usize,
    call_index: usize,
    tool_call: &ToolCall,
) -> Result<RenderToolCall, PromptError> {
    if !tool_call.kind.is_empty() && tool_call.kind != "function" {
        return Err(PromptError::unsupported_message(
            message_index,
            format!(
                "tool call {call_index} has unsupported kind {:?}",
                tool_call.kind
            ),
        ));
    }
    let name = qualified_name(&tool_call.function.name).map_err(|message| {
        PromptError::unsupported_message(
            message_index,
            format!("tool call {call_index}: {message}"),
        )
    })?;
    let arguments = if tool_call.function.arguments.is_empty() {
        Map::new()
    } else {
        let parsed: Value = serde_json::from_str(&tool_call.function.arguments).map_err(|error| {
            PromptError::unsupported_message(
                message_index,
                format!("tool call {call_index} arguments are not valid JSON: {error}"),
            )
        })?;
        match parsed {
            Value::Object(map) => map,
            _ => {
                return Err(PromptError::unsupported_message(
                    message_index,
                    format!("tool call {call_index} arguments must be a JSON object"),
                ));
            }
        }
    };
    Ok(RenderToolCall {
        id: tool_call.id.clone(),
        name,
        arguments,
    })
}

fn reorder_tool_results(messages: &mut [MergedMessage]) {
    let mut ids: Vec<String> = Vec::new();
    for message in messages.iter_mut() {
        match message {
            MergedMessage::Assistant { tool_calls, .. } if !tool_calls.is_empty() => {
                ids = tool_calls
                    .iter()
                    .map(|tool_call| tool_call.id.clone())
                    .collect();
            }
            MergedMessage::User { blocks } => {
                let tool_result_count = blocks
                    .iter()
                    .filter(|block| matches!(block, UserBlock::ToolResult { .. }))
                    .count();
                if tool_result_count > 1 {
                    let mut ordered = Vec::with_capacity(tool_result_count);
                    for block in blocks.iter() {
                        if let UserBlock::ToolResult { tool_call_id, .. } = block {
                            let mut order = 0usize;
                            for (position, id) in ids.iter().enumerate() {
                                if !id.is_empty() && id == tool_call_id {
                                    order = position;
                                }
                            }
                            ordered.push((order, block.clone()));
                        }
                    }
                    ordered.sort_by_key(|(order, _)| *order);
                    let mut ordered_iter = ordered.into_iter();
                    let mut reordered = Vec::with_capacity(blocks.len());
                    for block in blocks.iter() {
                        if matches!(block, UserBlock::ToolResult { .. }) {
                            if let Some((_, replacement)) = ordered_iter.next() {
                                reordered.push(replacement);
                            }
                        } else {
                            reordered.push(block.clone());
                        }
                    }
                    *blocks = reordered;
                }
            }
            _ => {}
        }
    }
}

fn qualified_name(name: &str) -> Result<String, String> {
    if let Some((namespace, rest)) = name.split_once("::") {
        if rest.contains("::") {
            return Err(format!("tool name must not contain '::': {rest}"));
        }
        return Ok(format!("{namespace}::{rest}"));
    }
    Ok(name.to_owned())
}

fn render_tools(tools: &[ToolDefinition]) -> Result<String, PromptError> {
    let mut schemas = Vec::with_capacity(tools.len());
    for (index, tool) in tools.iter().enumerate() {
        let name = qualified_name(&tool.name).map_err(|message| {
            PromptError::unsupported_option("tools", format!("tool definition {index}: {message}"))
        })?;
        let mut schema = String::new();
        schema.push_str("{\"name\": ");
        write_json_string(&name, &mut schema);
        schema.push_str(", \"description\": ");
        write_json_string(&tool.description, &mut schema);
        schema.push_str(", \"parameters\": ");
        write_json_value(&tool.parameters, &mut schema);
        schema.push('}');
        schemas.push(schema);
    }
    let mut output = String::new();
    output.push_str(TOOLS_PREAMBLE);
    output.push_str(&schemas.join("\n"));
    output.push_str(TOOLS_SUFFIX);
    Ok(output)
}

fn tojson(value: &Value) -> String {
    let mut output = String::new();
    write_json_value(value, &mut output);
    output
}
