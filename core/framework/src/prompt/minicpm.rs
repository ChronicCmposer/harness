use std::borrow::Cow;

use serde_json::Value;

use crate::config::TemplateOptions;
use crate::prompt::serialize::{python_number_string, tool_definition_tojson, write_json_value};
use crate::prompt::sha256::sha256_hex;
use crate::prompt::types::{PromptError, PromptInput, PromptRenderer};
use crate::tokenizer::minicpm_chat_template;
use crate::types::{ChatMessage, ToolCall, ToolDefinition};

pub const MINICPM_CHAT_TEMPLATE_SHA256: &str =
    "bc1f78ef8a86b6bdf64a056cf89dd0ac506db4f198ab363d85168e2500ab44dd";

const TOOLS_PREAMBLE: &str = "# Tools\n\nYou are provided with function signatures within <tools></tools> XML tags:\n<tools>";
const TOOLS_SUFFIX: &str = "\n</tools>\n\nTool usage guidelines:\n- You may call zero or more functions. If no function calls are needed, just answer normally and do not include any <function ... </function>.\n- When calling a function, return an XML object within <function ... </function> using:\n<function name=\"function-name\"><param name=\"param-name\">param-value</param></function>\n- param-value may be multi-line. If it contains <, & or newline characters, wrap it in a CDATA block: <param name=\"param-name\"><![CDATA[...multi-line value...]]></param>";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiniCpmTemplateOptions {
    pub enable_thinking: Option<bool>,
    pub add_generation_prompt: bool,
}

impl Default for MiniCpmTemplateOptions {
    fn default() -> Self {
        Self {
            enable_thinking: None,
            add_generation_prompt: true,
        }
    }
}

impl MiniCpmTemplateOptions {
    pub fn from_template_options(options: &TemplateOptions) -> Result<Self, PromptError> {
        if options.drop_thinking.is_some() {
            return Err(PromptError::unsupported_option(
                "drop_thinking",
                "MiniCPM5-2B does not support drop_thinking",
            ));
        }
        if options.reasoning_effort.is_some() {
            return Err(PromptError::unsupported_option(
                "reasoning_effort",
                "MiniCPM5-2B does not support reasoning_effort",
            ));
        }
        if !options.add_generation_prompt {
            return Err(PromptError::unsupported_option(
                "add_generation_prompt",
                "exact prompt accounting requires add_generation_prompt=true",
            ));
        }
        Ok(Self {
            enable_thinking: options.enable_thinking,
            add_generation_prompt: true,
        })
    }
}

pub fn verify_minicpm_template() -> Result<(), PromptError> {
    let template = minicpm_chat_template().map_err(|error| PromptError::TemplateAsset {
        template: "MiniCPM5-2B",
        message: error.to_string(),
    })?;
    let actual = sha256_hex(template);
    if actual != MINICPM_CHAT_TEMPLATE_SHA256 {
        return Err(PromptError::TemplateIntegrity {
            template: "MiniCPM5-2B",
            expected: MINICPM_CHAT_TEMPLATE_SHA256.to_owned(),
            actual,
        });
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub struct MiniCpmRenderer {
    _private: (),
}

impl MiniCpmRenderer {
    pub fn new() -> Result<Self, PromptError> {
        verify_minicpm_template()?;
        Ok(Self { _private: () })
    }
}

enum TemplateMessage<'a> {
    System(&'a str),
    User(Cow<'a, str>),
    Assistant {
        content: Option<&'a str>,
        reasoning_content: Option<&'a str>,
        tool_calls: &'a [ToolCall],
    },
    Tool {
        content: &'a str,
    },
}

impl PromptRenderer for MiniCpmRenderer {
    fn render(&self, input: &PromptInput) -> Result<String, PromptError> {
        let options = MiniCpmTemplateOptions::from_template_options(&input.template)?;
        let messages = build_messages(input)?;
        let system_offset = usize::from(input.system_prompt.is_some());
        let mut output = String::new();
        output.push_str("<s>");

        if !input.tools.is_empty() {
            let tool_definitions = render_tool_definitions(&input.tools);
            output.push_str("<|im_start|>system\n");
            if let Some(TemplateMessage::System(content)) = messages.first() {
                if content.contains("<tool_def_sep>") {
                    output.push_str(&content.replace("<tool_def_sep>", &tool_definitions));
                } else {
                    output.push_str(content);
                    output.push_str("\n\n");
                    output.push_str(&tool_definitions);
                }
            } else {
                output.push_str(tool_definitions.trim_start());
            }
            output.push_str("<|im_end|>\n");
        } else if let Some(TemplateMessage::System(content)) = messages.first() {
            output.push_str("<|im_start|>system\n");
            output.push_str(content);
            output.push_str("<|im_end|>\n");
        }

        for (index, message) in messages.iter().enumerate() {
            let is_first = index == 0;
            let is_last = index + 1 == messages.len();
            match message {
                TemplateMessage::System(_) => {}
                TemplateMessage::User(content) => {
                    output.push_str("<|im_start|>user\n");
                    output.push_str(content.as_ref());
                    output.push_str("<|im_end|>\n");
                }
                TemplateMessage::Assistant {
                    content,
                    reasoning_content,
                    tool_calls,
                } => {
                    let original_index = index.saturating_sub(system_offset);
                    render_assistant(
                        &mut output,
                        *content,
                        *reasoning_content,
                        tool_calls,
                        original_index,
                    )?;
                }
                TemplateMessage::Tool { content } => {
                    let previous_is_tool = index > 0
                        && matches!(messages[index - 1], TemplateMessage::Tool { .. });
                    let next_is_tool = index + 1 < messages.len()
                        && matches!(messages[index + 1], TemplateMessage::Tool { .. });
                    if is_first || !previous_is_tool {
                        output.push_str("<|im_start|>user");
                    }
                    output.push_str("\n<tool_response>\n");
                    output.push_str(content);
                    output.push_str("\n</tool_response>");
                    if is_last || !next_is_tool {
                        output.push_str("<|im_end|>\n");
                    }
                }
            }
        }

        output.push_str("<|im_start|>assistant\n");
        match options.enable_thinking {
            Some(true) => output.push_str("<think>\n"),
            Some(false) => output.push_str("<think>\n\n</think>\n\n"),
            None => {}
        }
        Ok(output)
    }
}

fn build_messages(input: &PromptInput) -> Result<Vec<TemplateMessage<'_>>, PromptError> {
    let mut messages = Vec::with_capacity(input.messages.len() + 1);
    if let Some(system_prompt) = &input.system_prompt {
        messages.push(TemplateMessage::System(system_prompt.as_str()));
    }
    for (index, message) in input.messages.iter().enumerate() {
        match message {
            ChatMessage::System { .. } => {
                return Err(PromptError::unsupported_role(index, "system"));
            }
            ChatMessage::User { content } => {
                messages.push(TemplateMessage::User(Cow::Borrowed(content.as_str())))
            }
            ChatMessage::SyntheticEvent { event } => {
                messages.push(TemplateMessage::User(Cow::Owned(event.rendered_content())))
            }
            ChatMessage::Assistant {
                content,
                reasoning_content,
                tool_calls,
            } => messages.push(TemplateMessage::Assistant {
                content: content.as_deref(),
                reasoning_content: reasoning_content.as_deref(),
                tool_calls: tool_calls.as_slice(),
            }),
            ChatMessage::Tool { content, .. } => messages.push(TemplateMessage::Tool {
                content: content.as_str(),
            }),
        }
    }
    if messages.is_empty() {
        return Err(PromptError::MissingMessages);
    }
    Ok(messages)
}

fn render_assistant(
    output: &mut String,
    content: Option<&str>,
    reasoning_content: Option<&str>,
    tool_calls: &[ToolCall],
    original_index: usize,
) -> Result<(), PromptError> {
    let mut content = content.unwrap_or("").to_owned();
    let mut reasoning = reasoning_content.map(str::to_owned);
    if reasoning.is_none() && content.contains("</think>") {
        let first_part = content.split("</think>").next().unwrap_or("");
        let last_part = content.split("</think>").last().unwrap_or("");
        let reasoning_part = first_part
            .trim_end_matches('\n')
            .split("<think>")
            .last()
            .unwrap_or("");
        reasoning = Some(reasoning_part.trim_start_matches('\n').to_owned());
        content = last_part.trim_start_matches('\n').to_owned();
    }
    let reasoning = reasoning.unwrap_or_default();
    let has_reasoning = !reasoning.is_empty();
    let reasoning = reasoning.trim_matches('\n');
    let content_without_leading_newlines = content.trim_start_matches('\n');

    output.push_str("<|im_start|>assistant\n");
    if has_reasoning {
        output.push_str("<think>\n");
        output.push_str(reasoning);
        output.push_str("\n</think>\n\n");
        output.push_str(content_without_leading_newlines);
    } else if !content.contains("<think>") && !content.contains("</think>") {
        output.push_str("<think>\n\n</think>\n\n");
        output.push_str(content_without_leading_newlines);
    } else {
        output.push_str(&content);
    }

    if !tool_calls.is_empty() {
        for (call_index, tool_call) in tool_calls.iter().enumerate() {
            if (call_index == 0 && !content.is_empty()) || call_index > 0 {
                output.push('\n');
            }
            if !tool_call.kind.is_empty() && tool_call.kind != "function" {
                return Err(PromptError::unsupported_message(
                    original_index,
                    format!(
                        "tool call {call_index} has unsupported kind {:?}",
                        tool_call.kind
                    ),
                ));
            }
            let function = &tool_call.function;
            output.push_str("<function name=\"");
            output.push_str(&function.name);
            output.push_str("\">");
            if !function.arguments.is_empty() {
                let parsed: Value = serde_json::from_str(&function.arguments).map_err(|error| {
                    PromptError::unsupported_message(
                        original_index,
                        format!("tool call {call_index} arguments are not valid JSON: {error}"),
                    )
                })?;
                let Value::Object(arguments) = parsed else {
                    return Err(PromptError::unsupported_message(
                        original_index,
                        format!("tool call {call_index} arguments must be a JSON object"),
                    ));
                };
                for (param_name, param_value) in arguments {
                    output.push_str("<param name=\"");
                    output.push_str(&param_name);
                    output.push_str("\">");
                    output.push_str(&render_param_value(&param_value));
                    output.push_str("</param>");
                }
            }
            output.push_str("</function>");
        }
    }
    output.push_str("<|im_end|>\n");
    Ok(())
}

fn render_param_value(value: &Value) -> String {
    let rendered = match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => python_number_string(number),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Null => "None".to_owned(),
        Value::Array(_) | Value::Object(_) => {
            let mut serialized = String::new();
            write_json_value(value, &mut serialized);
            return if serialized.contains('<')
                || serialized.contains('&')
                || serialized.contains('\n')
            {
                format!("<![CDATA[{serialized}]]>")
            } else {
                serialized
            };
        }
    };
    if rendered.contains('<') || rendered.contains('&') || rendered.contains('\n') {
        format!("<![CDATA[{rendered}]]>")
    } else {
        rendered
    }
}

fn render_tool_definitions(tools: &[ToolDefinition]) -> String {
    let mut output = String::new();
    output.push_str(TOOLS_PREAMBLE);
    for tool in tools {
        output.push('\n');
        output.push_str(&tool_definition_tojson(tool));
    }
    output.push_str(TOOLS_SUFFIX);
    output
}
