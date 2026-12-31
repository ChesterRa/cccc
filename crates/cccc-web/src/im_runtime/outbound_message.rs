use cccc_contracts::Event;
use cccc_contracts::reply_question::{self, Stored};
use serde_json::Value;

/// A reply in an IM chat reaches CCCC as an ordinary message, never as the
/// answer to a question, so a question tells the reader where to answer it.
const ANSWER_IN_WEB: &str = "Answer in CCCC Web under Waiting for you.";

pub(super) fn outbound_text(event: &Event, markdown_bold: bool) -> Option<String> {
    let text = event_text(event)?;
    let sender = sender_label(event);
    Some(if markdown_bold {
        format!("**{sender}**\n\n{text}")
    } else {
        format!("{sender}\n\n{text}")
    })
}

fn event_text(event: &Event) -> Option<String> {
    if event.kind != "system.notify" {
        // Only a question eligible for Waiting for you points there.
        if cccc_core::user_requests::is_request(event)
            && let Stored::Valid(question) = reply_question::stored(&event.data)
        {
            let context = question_context(&question);
            let choices = question.display_options();
            let mut parts = vec![question.prompt.as_str()];
            if !context.is_empty() {
                parts.push(context);
            }
            parts.extend(choices.as_deref());
            parts.push(ANSWER_IN_WEB);
            return Some(parts.join("\n\n"));
        }
        return event
            .data
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_owned);
    }
    let title = string_data(event, "title");
    let message = string_data(event, "text").or_else(|| string_data(event, "message"));
    match (title, message) {
        (Some(title), Some(message)) if title != message => Some(format!("{title}\n{message}")),
        (Some(title), _) => Some(title),
        (None, Some(message)) => Some(message),
        (None, None) => None,
    }
}

// Match the Web card: omit the prompt only when it is the entire context or
// its final paragraph. Slice the original so blank lines and indentation survive.
fn question_context(question: &reply_question::Question) -> &str {
    let prompt = question.prompt.trim();
    let context = question.context.trim_end();
    if context.trim_start() == prompt {
        return "";
    }
    let mut rest = context;
    while let Some((before, line)) = rest.rsplit_once('\n') {
        if line.trim().is_empty() {
            if context[rest.len()..].trim() == prompt {
                return before.trim_end();
            }
            break;
        }
        rest = before;
    }
    &question.context
}

fn string_data(event: &Event, key: &str) -> Option<String> {
    event
        .data
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn sender_label(event: &Event) -> &str {
    event
        .data
        .get("sender_title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or(&event.by)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message(sender_title: Option<Value>) -> Event {
        let mut event = Event::new("chat.message", "group");
        event.by = "actor-id".into();
        event.data.insert("text".into(), json!("result"));
        if let Some(sender_title) = sender_title {
            event.data.insert("sender_title".into(), sender_title);
        }
        event
    }

    #[test]
    fn prefers_trimmed_sender_title() {
        assert_eq!(
            outbound_text(&message(Some(json!(" Review Bot "))), false).as_deref(),
            Some("Review Bot\n\nresult")
        );
    }

    #[test]
    fn falls_back_to_actor_id_for_missing_or_blank_title() {
        for sender_title in [None, Some(json!(" \t\n "))] {
            assert_eq!(
                outbound_text(&message(sender_title), true).as_deref(),
                Some("**actor-id**\n\nresult")
            );
        }
    }

    fn question_message(question: &reply_question::Question, text: &str) -> Event {
        let mut event = message(Some(json!("Agent")));
        event.data.insert("text".into(), json!(text));
        event.data.insert("to".into(), json!(["user"]));
        event
            .data
            .insert("message_mode".into(), json!("request_reply"));
        event.data.insert(
            "question".into(),
            serde_json::to_value(question).expect("question json"),
        );
        event
    }

    fn choice() -> reply_question::Question {
        reply_question::Question::from_request(
            &json!({
                "v": 1,
                "prompt": "Release now?",
                "options": [{"label": "A. Ship it", "consequence": "Tag now."}, {"label": "Wait"}],
                "recommended": {"option_id": "A", "reason": "Tests pass."}
            }),
            "The build finished.",
        )
        .expect("choice question")
    }

    #[test]
    fn a_choice_points_to_the_web_instead_of_asking_for_a_reply_here() {
        let question = choice();
        assert!(question.text().contains("A. A. Ship it"));
        assert_eq!(
            outbound_text(&question_message(&question, &question.text()), true).as_deref(),
            Some(
                "**Agent**\n\nRelease now?\n\nThe build finished.\n\n\
                 A. Ship it — Tag now.\nB. Wait\nRecommended: A — Tests pass.\n\n\
                 Answer in CCCC Web under Waiting for you."
            )
        );
    }

    #[test]
    fn only_a_repeated_question_at_the_end_of_the_background_is_omitted() {
        for (context, expected) in [
            ("Where?", ""),
            ("First\n\n    code\n \nWhere?", "First\n\n    code\n\n"),
            ("First\r\n\r\nWhere?", "First\n\n"),
            ("Where?\n\nFirst", "Where?\n\nFirst\n\n"),
            ("First\nWhere?", "First\nWhere?\n\n"),
            ("First\n\nSay Where?", "First\n\nSay Where?\n\n"),
        ] {
            let question = reply_question::Question::from_request(
                &json!({"v": 1, "prompt": "Where?"}),
                context,
            )
            .expect("free answer question");
            assert_eq!(
                outbound_text(&question_message(&question, &question.text()), false),
                Some(format!("Agent\n\nWhere?\n\n{expected}{ANSWER_IN_WEB}")),
                "{context:?}"
            );
        }
    }

    #[test]
    fn a_free_answer_question_also_points_to_the_web() {
        let question = reply_question::Question::from_request(
            &json!({"v": 1, "prompt": "Which directory should I use?"}),
            "",
        )
        .expect("free answer question");
        assert_eq!(
            outbound_text(&question_message(&question, &question.text()), false).as_deref(),
            Some(
                "Agent\n\nWhich directory should I use?\n\nAnswer in CCCC Web under Waiting for you."
            )
        );
    }

    #[test]
    fn requests_without_a_readable_question_keep_their_text() {
        let question = choice();
        // Text that no longer matches its question is shown as stored.
        let altered = format!("{} Edited.", question.text());
        let mismatched = question_message(&question, &altered);
        // A request for a reply in the user's own words carries no question.
        let mut plain_request = message(Some(json!("Agent")));
        plain_request
            .data
            .insert("text".into(), json!("Reply with A, B, or your own answer."));
        plain_request
            .data
            .insert("message_mode".into(), json!("request_reply"));
        // A question that does not parse is also left alone.
        let mut unreadable = question_message(&question, &question.text());
        unreadable
            .data
            .insert("question".into(), json!({"v": 1, "options": "broken"}));
        // A well-formed question that is not a request, such as an imported
        // record sent as an ordinary message, is not under Waiting for you.
        let mut not_a_request = question_message(&question, &question.text());
        not_a_request
            .data
            .insert("message_mode".into(), json!("send"));

        assert_eq!(
            outbound_text(&mismatched, false).as_deref(),
            Some(format!("Agent\n\n{altered}").as_str())
        );
        assert_eq!(
            outbound_text(&not_a_request, false).as_deref(),
            Some(format!("Agent\n\n{}", question.text()).as_str())
        );
        assert_eq!(
            outbound_text(&plain_request, false).as_deref(),
            Some("Agent\n\nReply with A, B, or your own answer.")
        );
        assert_eq!(
            outbound_text(&unreadable, false).as_deref(),
            Some(format!("Agent\n\n{}", question.text()).as_str())
        );
    }

    #[test]
    fn renders_system_notification_title_and_message() {
        let mut event = Event::new("system.notify", "group");
        event.by = "system".into();
        event.data.insert("title".into(), json!("Build failed"));
        event
            .data
            .insert("message".into(), json!("Check the worker logs."));

        assert_eq!(
            outbound_text(&event, false).as_deref(),
            Some("system\n\nBuild failed\nCheck the worker logs.")
        );
    }

    #[test]
    fn system_notification_accepts_legacy_text_payload() {
        let mut event = Event::new("system.notify", "group");
        event.by = "system".into();
        event
            .data
            .insert("text".into(), json!("Scheduled reminder"));

        assert_eq!(
            outbound_text(&event, true).as_deref(),
            Some("**system**\n\nScheduled reminder")
        );
    }
}
