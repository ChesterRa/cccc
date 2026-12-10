use cccc_runtime::diagnostic;
use serde_json::Value;

// Record the evidence stage and sizes without logging user or provider text.
pub(super) fn invalid_envelope(generation: &str, event: &Value) {
    let item = &event["item"];
    diagnostic(format_args!(
        "Voice delegation rejected as invalid generation={generation} stage=provider_envelope \
         item_is_object={} id_bytes={:?} turn_id_bytes={:?}",
        item.is_object(),
        item["id"].as_str().map(str::len),
        item["user_bidi_turn_id"].as_str().map(str::len)
    ));
}

pub(super) fn invalid_content(
    generation: &str,
    stage: &'static str,
    evidence: &'static str,
    text_bytes: Option<usize>,
) {
    diagnostic(format_args!(
        "Voice delegation rejected as invalid generation={generation} stage={stage} \
         text_evidence={evidence} text_bytes={text_bytes:?}"
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejection_diagnostics_keep_shape_and_leave_input_out() {
        let temp = tempfile::tempdir().expect("diagnostic capture");
        let path = temp.path().join("cccc-web.log");
        let capture = cccc_runtime::log_diagnostics_to(&path).expect("route Web diagnostics");
        invalid_envelope(
            "voice-fixture",
            &json!({"item":{"id":"private-id", "user_bidi_turn_id": "private-turn", "content":[{"type":"input_text","text":"private-task"}]}}),
        );
        invalid_content("voice-fixture", "turn_transcript", "invalid", Some(12));
        invalid_content("voice-fixture", "turn_transcript", "conflict", None);
        drop(capture);
        let log = std::fs::read_to_string(path).expect("read diagnostic");
        let lines: Vec<_> = log
            .lines()
            .filter(|line| line.contains("generation=voice-fixture"))
            .collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains(
            "stage=provider_envelope item_is_object=true id_bytes=Some(10) turn_id_bytes=Some(12)"
        ));
        assert!(
            lines[1].contains("stage=turn_transcript text_evidence=invalid text_bytes=Some(12)")
        );
        assert!(lines[2].contains("stage=turn_transcript text_evidence=conflict text_bytes=None"));
        assert!(!log.contains("private-"), "input leaked into diagnostics");
    }
}
