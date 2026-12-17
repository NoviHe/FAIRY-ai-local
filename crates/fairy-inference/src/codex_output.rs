//! Bounded decoder for the text-only Codex CLI review profile.

use serde_json::Value;

const MAX_OUTPUT: usize = 2 * 1024 * 1024;
const MAX_ANSWER: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    ProcessFailed,
    Oversized,
    MalformedEvent,
    FailedEvent,
    UnexpectedActivity,
    Incomplete,
}

/// Decodes exactly one successful turn. Reasoning and diagnostic bodies never
/// become application output. Exit zero alone is insufficient.
pub fn decode_review(exit_success: bool, stdout: &[u8]) -> Result<String, DecodeError> {
    if !exit_success {
        return Err(DecodeError::ProcessFailed);
    }
    if stdout.len() > MAX_OUTPUT {
        return Err(DecodeError::Oversized);
    }
    let mut phase = Phase::Initial;
    let mut answer = None;
    for line in stdout.split(|byte| *byte == b'\n') {
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let event: Value = serde_json::from_slice(line).map_err(|_| DecodeError::MalformedEvent)?;
        let event_type = event["type"].as_str().ok_or(DecodeError::MalformedEvent)?;
        match (phase, event_type) {
            (_, "error" | "turn.failed") => return Err(DecodeError::FailedEvent),
            (Phase::Initial, "thread.started") => phase = Phase::Thread,
            (Phase::Thread, "turn.started") => phase = Phase::Started,
            (Phase::Started, "turn.completed") => phase = Phase::Completed,
            (Phase::Started, "item.started" | "item.updated" | "item.completed") => {
                let item = &event["item"];
                let kind = item["type"].as_str().ok_or(DecodeError::MalformedEvent)?;
                if matches!(
                    item["status"].as_str(),
                    Some("failed" | "denied" | "declined" | "cancelled")
                ) || kind == "error"
                {
                    return Err(DecodeError::FailedEvent);
                }
                match kind {
                    "reasoning" => {}
                    "agent_message" if event_type == "item.completed" => {
                        let text = item["text"].as_str().ok_or(DecodeError::MalformedEvent)?;
                        if text.len() > MAX_ANSWER {
                            return Err(DecodeError::Oversized);
                        }
                        answer = Some(text.trim().to_owned());
                    }
                    "agent_message" => {}
                    _ => return Err(DecodeError::UnexpectedActivity),
                }
            }
            _ => return Err(DecodeError::UnexpectedActivity),
        }
    }
    if phase != Phase::Completed {
        return Err(DecodeError::Incomplete);
    }
    answer
        .filter(|text| !text.is_empty())
        .ok_or(DecodeError::Incomplete)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Initial,
    Thread,
    Started,
    Completed,
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "{\"type\":\"thread.started\"}\r\n{\"type\":\"turn.started\"}\n";
    const DONE: &str = "{\"type\":\"turn.completed\"}\n";

    fn fixture(item: &str, done: bool) -> Vec<u8> {
        format!("{START}{item}\n{}", if done { DONE } else { "" }).into_bytes()
    }

    #[test]
    fn returns_only_the_final_completed_assistant_message() {
        let data = fixture(
            r#"{"type":"item.completed","item":{"type":"reasoning","text":"private reasoning"}}
{"type":"item.completed","item":{"type":"agent_message","text":"draft"}}
{"type":"item.completed","item":{"type":"agent_message","text":"Hasil vérifikasi ✓"}}"#,
            true,
        );
        assert_eq!(
            decode_review(true, &data).as_deref(),
            Ok("Hasil vérifikasi ✓")
        );
        assert_eq!(decode_review(false, &data), Err(DecodeError::ProcessFailed));
    }

    #[test]
    fn rejects_unfinished_malformed_and_oversized_output() {
        let message = r#"{"type":"item.completed","item":{"type":"agent_message","text":"OK"}}"#;
        assert_eq!(
            decode_review(true, &fixture(message, false)),
            Err(DecodeError::Incomplete)
        );
        assert_eq!(
            decode_review(true, &fixture("{", true)),
            Err(DecodeError::MalformedEvent)
        );
        assert_eq!(
            decode_review(true, &vec![b' '; MAX_OUTPUT + 1]),
            Err(DecodeError::Oversized)
        );
        let text = "a".repeat(MAX_ANSWER + 1);
        let message = serde_json::json!({"type":"item.completed","item":{"type":"agent_message","text":text}});
        assert_eq!(
            decode_review(true, &fixture(&message.to_string(), true)),
            Err(DecodeError::Oversized)
        );
    }

    #[test]
    fn rejects_denials_and_activity_outside_text_only_profile_even_on_exit_zero() {
        for event in [
            r#"{"type":"turn.failed"}"#,
            r#"{"type":"error","message":"synthetic denial"}"#,
            r#"{"type":"item.completed","item":{"type":"agent_message","status":"denied","text":"OK"}}"#,
        ] {
            assert_eq!(
                decode_review(true, &fixture(event, true)),
                Err(DecodeError::FailedEvent)
            );
        }
        for kind in [
            "command_execution",
            "file_change",
            "mcp_tool_call",
            "web_search",
        ] {
            let event = serde_json::json!({"type":"item.started","item":{"type":kind}});
            assert_eq!(
                decode_review(true, &fixture(&event.to_string(), true)),
                Err(DecodeError::UnexpectedActivity)
            );
        }
    }
}
