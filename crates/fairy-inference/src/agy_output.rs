//! Decoder for the proposed one-turn, text-only AGY profile.

use crate::codex_output::DecodeError;
use serde_json::Value;

pub fn decode_review(exit_success: bool, stdout: &[u8]) -> Result<String, DecodeError> {
    if !exit_success {
        return Err(DecodeError::ProcessFailed);
    }
    if stdout.len() > 2 * 1024 * 1024 {
        return Err(DecodeError::Oversized);
    }
    let mut conversation = None;
    let mut answer = None;
    for line in stdout.split(|byte| *byte == b'\n') {
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        if answer.is_some() {
            return Err(DecodeError::UnexpectedActivity);
        }
        let event: Value = serde_json::from_slice(line).map_err(|_| DecodeError::MalformedEvent)?;
        match (conversation.as_deref(), event["event"].as_str()) {
            (None, Some("init")) => {
                if event["init"]["permission_mode"] != "request-review" {
                    return Err(DecodeError::UnexpectedActivity);
                }
                let id = event["conversation_id"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or(DecodeError::MalformedEvent)?;
                conversation = Some(id.to_owned());
            }
            (Some(id), Some("step_update")) => {
                let step = &event["step_update"];
                if step["conversation_id"] != id
                    || !matches!(
                        step["step_type"].as_str(),
                        Some("user_input" | "agent_response" | "checkpoint")
                    )
                    || !matches!(step["state"].as_str(), Some("ACTIVE" | "DONE"))
                    || step.get("tool_name").is_some()
                    || step.get("tool_info").is_some()
                    || step.get("subagent_info").is_some()
                {
                    return Err(DecodeError::UnexpectedActivity);
                }
            }
            (Some(id), Some("result")) => {
                let result = &event["result"];
                if result["status"] != "SUCCESS" {
                    return Err(DecodeError::FailedEvent);
                }
                if result["conversation_id"] != id || result["num_turns"] != 1 {
                    return Err(DecodeError::UnexpectedActivity);
                }
                let text = result["response"]
                    .as_str()
                    .ok_or(DecodeError::MalformedEvent)?;
                if text.len() > 64 * 1024 {
                    return Err(DecodeError::Oversized);
                }
                answer = Some(text.trim().to_owned());
            }
            (_, None) => return Err(DecodeError::MalformedEvent),
            _ => return Err(DecodeError::UnexpectedActivity),
        }
    }
    answer
        .filter(|text| !text.is_empty())
        .ok_or(DecodeError::Incomplete)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INIT: &str = r#"{"event":"init","conversation_id":"fixture","init":{"permission_mode":"request-review"}}"#;
    const OK: &str = r#"{"event":"result","result":{"conversation_id":"fixture","status":"SUCCESS","num_turns":1,"response":"Final ✓"}}"#;

    fn decode(lines: &[&str]) -> Result<String, DecodeError> {
        decode_review(true, lines.join("\r\n").as_bytes())
    }

    #[test]
    fn accepts_one_final_text_result_and_discards_stream_deltas() {
        let step = r#"{"event":"step_update","step_update":{"conversation_id":"fixture","state":"ACTIVE","step_type":"agent_response","text_delta":"partial"}}"#;
        assert_eq!(decode(&[INIT, step, OK]).as_deref(), Ok("Final ✓"));
        assert_eq!(
            decode_review(false, OK.as_bytes()),
            Err(DecodeError::ProcessFailed)
        );
        assert_eq!(decode(&[INIT]), Err(DecodeError::Incomplete));
        assert_eq!(
            decode(&[INIT, OK, OK]),
            Err(DecodeError::UnexpectedActivity)
        );
    }

    #[test]
    fn rejects_permission_bypass_tool_steps_mismatched_id_and_error_results() {
        for text in [
            INIT.replace("request-review", "always-proceed"),
            OK.replace("fixture", "other"),
            OK.replace("\"num_turns\":1", "\"num_turns\":2"),
        ] {
            let result = if text.contains("always-proceed") {
                decode(&[&text, OK])
            } else {
                decode(&[INIT, &text])
            };
            assert_eq!(result, Err(DecodeError::UnexpectedActivity));
        }
        let tool = r#"{"event":"step_update","step_update":{"conversation_id":"fixture","state":"DONE","step_type":"tool","tool_name":"run_command"}}"#;
        assert_eq!(
            decode(&[INIT, tool, OK]),
            Err(DecodeError::UnexpectedActivity)
        );
        assert_eq!(
            decode(&[INIT, &OK.replace("SUCCESS", "ERROR")]),
            Err(DecodeError::FailedEvent)
        );
    }
}
