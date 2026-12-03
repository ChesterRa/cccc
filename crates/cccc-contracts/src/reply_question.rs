//! A structured choice question on a `request_reply` message to the user, and
//! the user's answer to it.
//!
//! The structure is authoritative. The daemon generates the message `text`
//! from it, so a client that reads only text still shows the whole question.
//! A reader accepts a stored question only while that generated text still
//! matches: an appended, imported or edited record can carry a structure and
//! a text that disagree, and the user must never answer a different question
//! than the one the requester reads.
//!
//! Limits count Unicode scalar values, never bytes or UTF-16 units. Values
//! over a limit are rejected, never truncated.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const VERSION: u64 = 1;
/// Answers with both a selected option and an accompanying note use their own shape.
pub const ANSWER_WITH_NOTE_VERSION: u64 = 2;
pub const MAX_CONTEXT_CHARS: usize = 4000;
pub const MAX_PROMPT_CHARS: usize = 500;
pub const MAX_LABEL_CHARS: usize = 80;
/// An option's consequence and the recommendation's reason.
pub const MAX_NOTE_CHARS: usize = 240;
pub const MAX_ANSWER_CHARS: usize = 4000;
/// Option ids in display order. A choice offers two to four of them; the
/// interface always adds its own free-text answer.
pub const OPTION_IDS: [&str; 4] = ["A", "B", "C", "D"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub v: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub context: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<QuestionOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<Recommendation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub consequence: String,
}

impl QuestionOption {
    /// The label for a place that prints the option's id in front of it.
    /// Requesters often letter options themselves ("A. Ship now", "A：现在做",
    /// "A 现在做"), which would show the id twice. Only the option's own id is
    /// dropped, and only before a separator or before a space and a non-ASCII
    /// character; after an ASCII separator a space or a non-ASCII character must
    /// follow, so "A.M. slot" stays whole. A dash (— or –) is a separator only
    /// with a space on each side, so "A—B testing" stays whole. Another option's
    /// letter ("A 之外…") is a reference and stays, and so does a label that
    /// would be left empty.
    /// The stored label, the message text and answer receipts keep the original.
    pub fn display_label(&self) -> &str {
        let label = self.label.as_str();
        let Some(rest) = label.trim_start().strip_prefix(self.id.as_str()) else {
            return label;
        };
        let spaced = rest.trim_start();
        let mut chars = spaced.chars();
        let shown = match chars.next() {
            Some(separator @ ('.' | ':' | ')'))
                if chars
                    .next()
                    .is_some_and(|next| next.is_whitespace() || !next.is_ascii()) =>
            {
                &spaced[separator.len_utf8()..]
            }
            Some(separator @ ('．' | '、' | '：' | '）')) => &spaced[separator.len_utf8()..],
            Some(separator @ ('—' | '–'))
                if spaced.len() < rest.len() && chars.next().is_some_and(char::is_whitespace) =>
            {
                &spaced[separator.len_utf8()..]
            }
            Some('—' | '–') => return label,
            Some(next) if spaced.len() < rest.len() && !next.is_ascii() => spaced,
            _ => return label,
        }
        .trim_start();
        if shown.is_empty() { label } else { shown }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recommendation {
    pub option_id: String,
    pub reason: String,
}

/// The sender's shape: the daemon assigns option ids and takes the context
/// from the message text, so an agent never passes the context twice.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestionInput {
    v: u64,
    prompt: String,
    #[serde(default)]
    options: Vec<OptionInput>,
    #[serde(default)]
    recommended: Option<Recommendation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionInput {
    label: String,
    #[serde(default)]
    consequence: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub v: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option_id: Option<String>,
    /// Kept exactly as written; emptiness is judged after trimming.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Version 2 only: a nonempty explanation attached to a selected option.
    /// It is kept exactly as written; emptiness is judged after trimming.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    pub field: String,
    pub message: String,
    pub limit: Option<usize>,
    pub actual: Option<usize>,
}

impl FieldError {
    fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
            limit: None,
            actual: None,
        }
    }
}

impl std::fmt::Display for FieldError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

/// What a reader may rely on for a stored message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stored {
    /// No question: an ordinary message.
    None,
    Valid(Question),
    /// A question that is malformed, of an unknown version, or no longer
    /// matches the message text. Show the text; accept only plain replies.
    Unavailable,
}

impl Question {
    /// Build the stored question from a send request's `question` argument
    /// and the message text, which becomes the question's context.
    pub fn from_request(input: &Value, text: &str) -> Result<Self, FieldError> {
        let version = input.get("v").and_then(Value::as_u64);
        if version != Some(VERSION) {
            return Err(FieldError::new(
                "question.v",
                format!("question version must be {VERSION}"),
            ));
        }
        let input: QuestionInput = serde_json::from_value(input.clone())
            .map_err(|error| FieldError::new("question", error.to_string()))?;
        let question = Self {
            v: input.v,
            context: text.trim().to_owned(),
            prompt: input.prompt.trim().to_owned(),
            options: input
                .options
                .into_iter()
                .enumerate()
                // Options past the last id stay unlabelled; `validate` refuses them.
                .map(|(index, option)| QuestionOption {
                    id: OPTION_IDS.get(index).copied().unwrap_or_default().into(),
                    label: option.label.trim().to_owned(),
                    consequence: option.consequence.trim().to_owned(),
                })
                .collect(),
            recommended: input.recommended.map(|recommended| Recommendation {
                option_id: recommended.option_id.trim().to_owned(),
                reason: recommended.reason.trim().to_owned(),
            }),
        };
        question.validate()?;
        Ok(question)
    }

    pub fn validate(&self) -> Result<(), FieldError> {
        if self.v != VERSION {
            return Err(FieldError::new(
                "question.v",
                format!("question version must be {VERSION}"),
            ));
        }
        within("question.context", &self.context, MAX_CONTEXT_CHARS)?;
        required("question.prompt", &self.prompt, MAX_PROMPT_CHARS)?;
        if self.options.len() == 1 {
            return Err(FieldError {
                limit: Some(2),
                actual: Some(1),
                ..FieldError::new(
                    "question.options",
                    "a choice needs two to four options; ask without options for a free answer",
                )
            });
        }
        if self.options.len() > OPTION_IDS.len() {
            return Err(FieldError {
                limit: Some(OPTION_IDS.len()),
                actual: Some(self.options.len()),
                ..FieldError::new("question.options", "offer at most four options")
            });
        }
        for (index, (option, id)) in self.options.iter().zip(OPTION_IDS).enumerate() {
            let field = format!("question.options[{index}]");
            if option.id != id {
                return Err(FieldError::new(
                    format!("{field}.id"),
                    format!("option ids are A, B, C and D in order; expected {id}"),
                ));
            }
            required(&format!("{field}.label"), &option.label, MAX_LABEL_CHARS)?;
            single_line(&format!("{field}.label"), &option.label)?;
            within(
                &format!("{field}.consequence"),
                &option.consequence,
                MAX_NOTE_CHARS,
            )?;
            single_line(&format!("{field}.consequence"), &option.consequence)?;
            if self.options[..index]
                .iter()
                .any(|earlier| earlier.label == option.label)
            {
                return Err(FieldError::new(
                    format!("{field}.label"),
                    "options must have different labels",
                ));
            }
        }
        if let Some(recommended) = &self.recommended {
            if self.option(&recommended.option_id).is_none() {
                return Err(FieldError::new(
                    "question.recommended.option_id",
                    "recommend one of the offered options",
                ));
            }
            required(
                "question.recommended.reason",
                &recommended.reason,
                MAX_NOTE_CHARS,
            )?;
            single_line("question.recommended.reason", &recommended.reason)?;
        }
        Ok(())
    }

    pub fn option(&self, id: &str) -> Option<&QuestionOption> {
        self.options.iter().find(|option| option.id == id)
    }

    /// The complete message text for clients that read only text.
    pub fn text(&self) -> String {
        let mut parts = self.parts(false);
        if !self.options.is_empty() {
            let ids = self
                .options
                .iter()
                .map(|option| option.id.as_str())
                .collect::<Vec<_>>();
            parts.push(format!(
                "Reply with {}, or your own answer.",
                ids.join(", ")
            ));
        }
        parts.join("\n\n")
    }

    /// [`Self::text`] without its closing instruction to reply with an option,
    /// for clients where a reply in the same channel is not recorded as the answer.
    /// It is only shown, never stored or compared, so options use
    /// [`QuestionOption::display_label`].
    pub fn text_without_reply_instruction(&self) -> String {
        self.parts(true).join("\n\n")
    }

    /// `display` picks [`QuestionOption::display_label`]; the stored text, which
    /// [`stored`] compares, always uses the labels as written.
    fn parts(&self, display: bool) -> Vec<String> {
        let mut parts = Vec::new();
        if !self.context.is_empty() {
            parts.push(self.context.clone());
        }
        parts.push(self.prompt.clone());
        if !self.options.is_empty() {
            let mut lines = self
                .options
                .iter()
                .map(|option| {
                    let label = if display {
                        option.display_label()
                    } else {
                        option.label.as_str()
                    };
                    if option.consequence.is_empty() {
                        format!("{}. {label}", option.id)
                    } else {
                        format!("{}. {label} — {}", option.id, option.consequence)
                    }
                })
                .collect::<Vec<_>>();
            if let Some(recommended) = &self.recommended {
                lines.push(format!(
                    "Recommended: {} — {}",
                    recommended.option_id, recommended.reason
                ));
            }
            parts.push(lines.join("\n"));
        }
        parts
    }
}

/// Read the question of a stored `chat.message`, checking it against the
/// stored text rather than trusting either one alone.
pub fn stored(data: &Map<String, Value>) -> Stored {
    let Some(value) = data.get("question").filter(|value| !value.is_null()) else {
        return Stored::None;
    };
    let Ok(question) = serde_json::from_value::<Question>(value.clone()) else {
        return Stored::Unavailable;
    };
    let text = data.get("text").and_then(Value::as_str).unwrap_or_default();
    if question.validate().is_err() || question.text() != text {
        return Stored::Unavailable;
    }
    Stored::Valid(question)
}

impl Answer {
    pub fn parse(value: &Value) -> Result<Self, FieldError> {
        // The versions have distinct shapes even when an extra field is null:
        // adding V2 must not make an invalid V1 record valid.
        if let Some(fields) = value.as_object() {
            match fields.get("v").and_then(Value::as_u64) {
                Some(VERSION) if fields.contains_key("note") => {
                    return Err(FieldError::new("answer", "version 1 cannot contain note"));
                }
                Some(ANSWER_WITH_NOTE_VERSION) if fields.contains_key("text") => {
                    return Err(FieldError::new("answer", "version 2 cannot contain text"));
                }
                _ => {}
            }
        }
        let answer: Self = serde_json::from_value(value.clone())
            .map_err(|error| FieldError::new("answer", error.to_string()))?;
        match (answer.v, &answer.option_id, &answer.text, &answer.note) {
            (VERSION, Some(option_id), None, None) if !option_id.trim().is_empty() => {}
            (VERSION, None, Some(text), None) => {
                if text.trim().is_empty() {
                    return Err(FieldError::new("answer.text", "write an answer"));
                }
                within("answer.text", text, MAX_ANSWER_CHARS)?;
            }
            (ANSWER_WITH_NOTE_VERSION, Some(option_id), None, Some(note))
                if !option_id.trim().is_empty() =>
            {
                if note.trim().is_empty() {
                    return Err(FieldError::new("answer.note", "write a note"));
                }
                within("answer.note", note, MAX_ANSWER_CHARS)?;
            }
            (version, _, _, _) if version != VERSION && version != ANSWER_WITH_NOTE_VERSION => {
                return Err(FieldError::new("answer.v", "unsupported answer version"));
            }
            _ => {
                return Err(FieldError::new(
                    "answer",
                    "give a version 1 option or text, or a version 2 option and note",
                ));
            }
        }
        Ok(answer)
    }

    /// The reply text a requester reads. A choice names the option; free text
    /// stays exactly as written.
    pub fn reply_text(&self, question: &Question) -> Result<String, FieldError> {
        if let Some(option_id) = &self.option_id {
            let option = question.option(option_id).ok_or_else(|| {
                FieldError::new("answer.option_id", "choose one of the offered options")
            })?;
            let selected = format!("Selected {}: {}", option.id, option.label);
            return Ok(match &self.note {
                Some(note) => format!("{selected}\n\nNote: {note}"),
                None => selected,
            });
        }
        let text = self.text.clone().unwrap_or_default();
        Ok(if question.options.is_empty() {
            text
        } else {
            format!("Other: {text}")
        })
    }
}

fn required(field: &str, value: &str, limit: usize) -> Result<(), FieldError> {
    if value.trim().is_empty() {
        return Err(FieldError::new(field, "must not be empty"));
    }
    within(field, value, limit)
}

fn within(field: &str, value: &str, limit: usize) -> Result<(), FieldError> {
    let actual = value.chars().count();
    if actual > limit {
        return Err(FieldError {
            limit: Some(limit),
            actual: Some(actual),
            ..FieldError::new(field, format!("must be at most {limit} characters"))
        });
    }
    Ok(())
}

fn single_line(field: &str, value: &str) -> Result<(), FieldError> {
    if value.contains(['\n', '\r']) {
        return Err(FieldError::new(field, "must be a single line"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn choice() -> Value {
        json!({
            "v": 1,
            "prompt": "Where should the task count go?",
            "options": [
                {"label": "Group page only", "consequence": "the main screen stays simple"},
                {"label": "Add a column"}
            ],
            "recommended": {"option_id": "A", "reason": "60 columns is a hard limit"}
        })
    }

    #[test]
    fn a_request_becomes_a_question_with_ordered_ids_and_its_full_text() {
        let question =
            Question::from_request(&choice(), "  The TUI is narrow.\n").expect("question");
        assert_eq!(question.context, "The TUI is narrow.");
        assert_eq!(
            question
                .options
                .iter()
                .map(|option| option.id.as_str())
                .collect::<Vec<_>>(),
            ["A", "B"]
        );
        assert_eq!(
            question.text(),
            "The TUI is narrow.\n\nWhere should the task count go?\n\n\
             A. Group page only — the main screen stays simple\n\
             B. Add a column\n\
             Recommended: A — 60 columns is a hard limit\n\n\
             Reply with A, B, or your own answer."
        );
        assert_eq!(
            question.text_without_reply_instruction(),
            "The TUI is narrow.\n\nWhere should the task count go?\n\n\
             A. Group page only — the main screen stays simple\n\
             B. Add a column\n\
             Recommended: A — 60 columns is a hard limit"
        );
    }

    #[test]
    fn a_choice_offers_up_to_four_options() {
        let question = Question::from_request(
            &json!({
                "v": 1,
                "prompt": "Which?",
                "options": [{"label": "one"}, {"label": "two"}, {"label": "three"}, {"label": "four"}],
                "recommended": {"option_id": "D", "reason": "last"}
            }),
            "",
        )
        .expect("question");
        assert_eq!(
            question.text(),
            "Which?\n\nA. one\nB. two\nC. three\nD. four\nRecommended: D — last\n\n\
             Reply with A, B, C, D, or your own answer."
        );
        let selected = Answer::parse(&json!({"v": 1, "option_id": "D"})).expect("choice");
        assert_eq!(
            selected.reply_text(&question).expect("text"),
            "Selected D: four"
        );
    }

    #[test]
    fn a_question_without_options_asks_for_free_input_only() {
        let question = Question::from_request(
            &json!({"v": 1, "prompt": "Which directory should I use?"}),
            "",
        )
        .expect("question");
        assert_eq!(question.text(), "Which directory should I use?");
        assert_eq!(question.text_without_reply_instruction(), question.text());
    }

    #[test]
    fn invalid_requests_name_the_field_and_the_limit() {
        let cases = [
            (json!({"v": 2, "prompt": "p"}), "question.v"),
            (json!({"v": 1, "prompt": " "}), "question.prompt"),
            (
                json!({"v": 1, "prompt": "p", "options": [{"label": "only"}]}),
                "question.options",
            ),
            (
                json!({"v": 1, "prompt": "p", "options": [{"label": "a"}, {"label": "b"}, {"label": "c"}, {"label": "d"}, {"label": "e"}]}),
                "question.options",
            ),
            (
                json!({"v": 1, "prompt": "p", "options": [{"label": "same"}, {"label": "same"}]}),
                "question.options[1].label",
            ),
            (
                json!({"v": 1, "prompt": "p", "options": [{"label": "a\nb"}, {"label": "c"}]}),
                "question.options[0].label",
            ),
            (
                json!({"v": 1, "prompt": "p", "options": [{"label": "a"}, {"label": "b"}], "recommended": {"option_id": "C", "reason": "r"}}),
                "question.recommended.option_id",
            ),
            (
                json!({"v": 1, "prompt": "p", "recommended": {"option_id": "A", "reason": "r"}}),
                "question.recommended.option_id",
            ),
            (json!({"v": 1, "prompt": "p", "extra": true}), "question"),
        ];
        for (input, field) in cases {
            let error = Question::from_request(&input, "").expect_err("invalid");
            assert_eq!(error.field, field, "{input}");
        }
        let long = Question::from_request(&json!({"v": 1, "prompt": "é".repeat(501)}), "")
            .expect_err("too long");
        assert_eq!(
            (error_fields(&long)),
            ("question.prompt", Some(500), Some(501))
        );
        // Limits count characters, not bytes: 500 two-byte characters fit.
        Question::from_request(&json!({"v": 1, "prompt": "é".repeat(500)}), "").expect("fits");
    }

    fn error_fields(error: &FieldError) -> (&str, Option<usize>, Option<usize>) {
        (error.field.as_str(), error.limit, error.actual)
    }

    #[test]
    fn a_stored_question_is_trusted_only_while_its_text_matches() {
        let question = Question::from_request(&choice(), "context").expect("question");
        let data = |text: &str, value: Value| {
            json!({"text": text, "question": value})
                .as_object()
                .cloned()
                .expect("data")
        };
        let value = serde_json::to_value(&question).expect("value");
        assert_eq!(
            stored(&data(&question.text(), value.clone())),
            Stored::Valid(question.clone())
        );
        assert_eq!(
            stored(&data("a different text", value.clone())),
            Stored::Unavailable
        );
        let mut reordered = value.clone();
        reordered["options"][0]["id"] = json!("B");
        reordered["options"][1]["id"] = json!("A");
        assert_eq!(
            stored(&data(&question.text(), reordered)),
            Stored::Unavailable
        );
        let mut future = value;
        future["v"] = json!(2);
        assert_eq!(stored(&data(&question.text(), future)), Stored::Unavailable);
        assert_eq!(
            stored(&json!({"text": "plain"}).as_object().cloned().expect("data")),
            Stored::None
        );
    }

    #[test]
    fn answers_choose_one_offered_option_or_keep_free_text_verbatim() {
        let question = Question::from_request(&choice(), "").expect("question");
        let selected = Answer::parse(&json!({"v": 1, "option_id": "B"})).expect("choice");
        assert_eq!(
            selected.reply_text(&question).expect("text"),
            "Selected B: Add a column"
        );
        let unknown = Answer::parse(&json!({"v": 1, "option_id": "C"})).expect("shape");
        assert_eq!(
            unknown
                .reply_text(&question)
                .expect_err("not offered")
                .field,
            "answer.option_id"
        );
        let written = "  both, but the group page first\n";
        let other = Answer::parse(&json!({"v": 1, "text": written})).expect("text");
        assert_eq!(other.text.as_deref(), Some(written));
        assert_eq!(
            other.reply_text(&question).expect("text"),
            format!("Other: {written}")
        );
        let open = Question::from_request(&json!({"v": 1, "prompt": "Path?"}), "").expect("open");
        assert_eq!(other.reply_text(&open).expect("text"), written);
        for invalid in [
            json!({"v": 1}),
            json!({"v": 1, "option_id": "A", "text": "x"}),
            json!({"v": 1, "text": " \n "}),
            json!({"v": 2, "option_id": "A"}),
            json!({"v": 1, "option_id": "A", "extra": 1}),
            json!({"v": 1, "text": "x".repeat(MAX_ANSWER_CHARS + 1)}),
        ] {
            assert!(Answer::parse(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn a_choice_with_a_note_has_its_own_version_and_preserves_user_text() {
        let question = Question::from_request(&choice(), "").expect("question");
        let note = "  中文 and a condition\nsecond line\n";
        let value = json!({"v": 2, "option_id": "B", "note": note});
        let answer = Answer::parse(&value).expect("choice and note");
        assert_eq!(serde_json::to_value(&answer).expect("serialized"), value);
        assert_eq!(
            answer.reply_text(&question).expect("reply"),
            format!("Selected B: Add a column\n\nNote: {note}")
        );
        let unknown =
            Answer::parse(&json!({"v": 2, "option_id": "C", "note": "x"})).expect("valid shape");
        assert_eq!(
            unknown
                .reply_text(&question)
                .expect_err("not offered")
                .field,
            "answer.option_id"
        );
        for invalid in [
            json!({"v": 1, "option_id": "A", "note": "x"}),
            json!({"v": 1, "option_id": "A", "note": null}),
            json!({"v": 2, "option_id": "A"}),
            json!({"v": 2, "option_id": "A", "note": " \n "}),
            json!({"v": 2, "note": "x"}),
            json!({"v": 2, "option_id": "A", "note": "x", "text": "also other"}),
            json!({"v": 2, "option_id": "A", "note": "x", "text": null}),
            json!({"v": 2, "option_id": "A", "note": "x", "extra": true}),
            json!({"v": 3, "option_id": "A", "note": "x"}),
            json!({"v": 2, "option_id": "A", "note": "é".repeat(MAX_ANSWER_CHARS + 1)}),
        ] {
            assert!(Answer::parse(&invalid).is_err(), "{invalid}");
        }
        let max = json!({"v": 2, "option_id": "A", "note": "é".repeat(MAX_ANSWER_CHARS)});
        Answer::parse(&max).expect("limit counts characters rather than bytes");
    }

    /// Labels as requesters wrote them; the web model test uses the same cases.
    #[test]
    fn a_displayed_label_drops_only_the_options_own_letter() {
        let shown = |id: &str, label: &str| {
            QuestionOption {
                id: id.into(),
                label: label.into(),
                consequence: String::new(),
            }
            .display_label()
            .to_owned()
        };
        for (id, label, expected) in [
            ("A", "A. 会话运行中自动送回", "会话运行中自动送回"),
            ("A", "A：放到标题旁（左上）", "放到标题旁（左上）"),
            (
                "A",
                "A 单独提交，标准库作为下一个里程碑",
                "单独提交，标准库作为下一个里程碑",
            ),
            ("B", "B. 交给 waterbang", "交给 waterbang"),
            ("C", "C、分开做", "分开做"),
            ("D", "D）这一版不做", "这一版不做"),
            ("A", "A) Ship now", "Ship now"),
            ("B", "B: Wait", "Wait"),
            ("B", "B Files 挪到左栏", "B Files 挪到左栏"),
            (
                "B",
                "A 之外，再加写测试、做图片两格。",
                "A 之外，再加写测试、做图片两格。",
            ),
            ("C", "B：所有入口一次改完", "B：所有入口一次改完"),
            ("A", "A — Ship now", "Ship now"),
            ("B", "B – 以后再说", "以后再说"),
            ("A", "A—B testing", "A—B testing"),
            ("A", "A —x", "A —x"),
            ("A", "A.M. slot", "A.M. slot"),
            ("A", "A team", "A team"),
            ("A", "A/B test", "A/B test"),
            ("A", "Apple", "Apple"),
            ("A", "A.", "A."),
            ("A", "A", "A"),
            ("A", "A\u{85}中文", "中文"),
            ("A", "A\u{feff}中文", "A\u{feff}中文"),
        ] {
            assert_eq!(shown(id, label), expected, "{id} {label}");
        }
    }

    #[test]
    fn only_the_shown_text_uses_displayed_labels() {
        let question = Question::from_request(
            &json!({"v": 1, "prompt": "Which?", "options": [{"label": "A. 现在做"}, {"label": "B. 以后再说"}]}),
            "",
        )
        .expect("question");
        assert_eq!(
            question.text(),
            "Which?\n\nA. A. 现在做\nB. B. 以后再说\n\nReply with A, B, or your own answer."
        );
        assert_eq!(
            question.text_without_reply_instruction(),
            "Which?\n\nA. 现在做\nB. 以后再说"
        );
        let data = json!({"text": question.text(), "question": question})
            .as_object()
            .cloned()
            .expect("data");
        assert_eq!(stored(&data), Stored::Valid(question.clone()));
        let selected = Answer::parse(&json!({"v": 1, "option_id": "A"})).expect("choice");
        assert_eq!(
            selected.reply_text(&question).expect("text"),
            "Selected A: A. 现在做"
        );
    }
}
