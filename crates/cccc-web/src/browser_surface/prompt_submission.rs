use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use chromiumoxide::Page;
use chromiumoxide::cdp::browser_protocol::input::InsertTextParams;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::BrowserSurfaces;
use super::navigation::goto_dom_content_loaded;

const COMPOSER_SELECTOR: &str = "[data-cccc-web-model-composer=\"cccc-web-model-composer\"]";
const COMPOSER_TIMEOUT: Duration = Duration::from_secs(30);
const PROMPT_STAGING_TIMEOUT: Duration = Duration::from_secs(3);
const SEND_CONTROL_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const SUBMISSION_EVIDENCE_TIMEOUT: Duration = Duration::from_secs(8);
const POLL_INTERVAL: Duration = Duration::from_millis(150);
const SEND_STABILITY_INTERVAL: Duration = Duration::from_millis(300);
pub(crate) const BOUND_CONVERSATION_ERROR_MARKER: &str = "chatgpt_bound_conversation_unavailable:";

pub(crate) enum PromptSubmissionOutcome {
    Verified(Value),
    Deferred(Value),
    Ambiguous(Value),
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ComposerCandidate {
    selector: String,
    descriptor: String,
    draft_chars: Option<usize>,
    draft_attachments: bool,
    verification_required: bool,
    login_required: bool,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct SendProbe {
    selector: String,
    descriptor: String,
    running: bool,
    stop_visible: bool,
    send_candidate_count: usize,
    point: Option<SendPoint>,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
struct SendPoint {
    x: f64,
    y: f64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RequestSubmitResult {
    action: String,
    invoked: bool,
    unsafe_state: bool,
    error: String,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct SubmissionSnapshot {
    url: String,
    echo_found: bool,
    running: bool,
    stop_visible: bool,
    composer_exact: bool,
    composer_contains_prompt: bool,
    composer_chars: usize,
    user_message_count: usize,
    send_enabled_count: usize,
}

enum SendReadiness {
    Ready(SendProbe),
    Deferred(SendProbe),
    Missing(SendProbe),
}

struct SubmissionAttempt<'a> {
    prompt: &'a str,
    needles: &'a [String],
    input: &'a str,
    action: &'a str,
    baseline: &'a SubmissionSnapshot,
}

impl BrowserSurfaces {
    /// Observe a late/manual send without navigating, touching the draft or
    /// invoking Send. Only the exact batch in a user message is a receipt.
    pub(crate) async fn inspect_delivery_receipt(
        &self,
        key: &str,
        target_url: &str,
        marker: &str,
    ) -> Result<Option<Value>> {
        if target_url.is_empty() || marker.is_empty() {
            return Ok(None);
        }
        let page = self.page(key).await?;
        let payload = serde_json::to_string(&json!({
            "prompt":"", "needles":[marker]
        }))?;
        let observed = page
            .evaluate(super::chatgpt_dom::with_messages(
                INSPECT_SUBMISSION_SCRIPT,
                &payload,
            ))
            .await?
            .into_value::<SubmissionSnapshot>()?;
        let same_target = if is_chatgpt_url(target_url) {
            conversation_target_matches(target_url, &observed.url)
        } else {
            target_url == observed.url
        };
        if !same_target
            || !observed.echo_found
            || self.page(key).await?.target_id() != page.target_id()
        {
            return Ok(None);
        }
        Ok(Some(json!({
            "submitted":true, "submission_evidence":"message_echo",
            "send_selector":"", "observed":observed,
            "recovered_from":"submission_ambiguous"
        })))
    }

    pub(crate) async fn inspect_staged_prompt(
        &self,
        key: &str,
        target_url: &str,
        prompt: &str,
    ) -> Result<Value> {
        let page = self.page(key).await?;
        let _ = wait_for_composer(&page).await?;
        let snapshot = inspect_submission(&page, prompt, &submission_needles(prompt)).await?;
        let recoverable = recoverable_staged_draft(target_url, &snapshot);
        self.record_page_state(key, &page).await;
        Ok(json!({
            "recoverable":recoverable,
            "expected_target_url":target_url,
            "observed":snapshot
        }))
    }

    pub(crate) async fn submit_delivery_prompt(
        &self,
        key: &str,
        target_url: &str,
        prompt: &str,
        expected_staged_draft: Option<&str>,
    ) -> Result<PromptSubmissionOutcome> {
        self.submit_prompt(key, target_url, prompt, expected_staged_draft, None)
            .await
    }

    pub(crate) async fn submit_pairing_prompt(
        &self,
        key: &str,
        target: &super::PairingPage,
        prompt: &str,
    ) -> Result<PromptSubmissionOutcome> {
        self.submit_prompt(key, "", prompt, None, Some(target))
            .await
    }

    async fn submit_prompt(
        &self,
        key: &str,
        target_url: &str,
        prompt: &str,
        expected_staged_draft: Option<&str>,
        pairing: Option<&super::PairingPage>,
    ) -> Result<PromptSubmissionOutcome> {
        if prompt.trim().is_empty() {
            bail!("browser prompt is empty");
        }
        let page = self.page(key).await?;
        if let Some(target) = pairing {
            target.check_before_send(self, key).await?;
        }
        // Recovery owns one exact draft on the current page, not permission to
        // navigate back and replace whatever is there after a user changes tabs.
        if expected_staged_draft.is_none() {
            if has_chatgpt_conversation_route(target_url) {
                self.align_chatgpt_conversation_target(key, target_url, Duration::from_secs(5))
                    .await?;
            } else if !target_url.is_empty() {
                let current = page.url().await?.unwrap_or_default();
                if !same_page(&current, target_url) {
                    goto_dom_content_loaded(&page, target_url).await?;
                }
            }
        }
        // Pairing retries share their explanatory prefix, but each carries a
        // different code. Only the complete setup message identifies this send.
        let needles = if pairing.is_some() {
            vec![prompt.to_owned()]
        } else {
            submission_needles(prompt)
        };
        let existing = inspect_submission(&page, prompt, &needles).await?;
        if existing.echo_found && expected_staged_draft.is_none() {
            self.record_page_state(key, &page).await;
            return Ok(PromptSubmissionOutcome::Verified(evidence(
                true,
                "existing:message_echo",
                "message_echo",
                "",
                &existing,
                &existing,
            )));
        }

        let composer = wait_for_composer(&page).await?;
        let staged = inspect_submission(&page, prompt, &needles).await?;
        let owns_staged_draft = if let Some(expected) = expected_staged_draft {
            let previous =
                inspect_submission(&page, expected, &submission_needles(expected)).await?;
            if !recoverable_staged_draft(target_url, &previous) {
                return Ok(PromptSubmissionOutcome::Ambiguous(evidence(
                    false,
                    "",
                    "staged_draft_changed",
                    &composer.descriptor,
                    &previous,
                    &previous,
                )));
            }
            true
        } else {
            false
        };
        // CCCC sends text only, so an attachment is part of an existing draft,
        // even when its text box is empty.
        let holds_attachment = !staged.composer_exact && composer_has_attachments(&page).await?;
        if !staged.composer_exact
            && (holds_attachment || (staged.composer_chars > 0 && !owns_staged_draft))
        {
            // A previous delivery or a human may own this draft. Never replace
            // it, including if it appeared after the pre-claim readiness check.
            return Ok(PromptSubmissionOutcome::Ambiguous(evidence(
                false,
                "",
                "composer_occupied",
                &composer.descriptor,
                &staged,
                &staged,
            )));
        }
        if !staged.composer_exact {
            if let Some(target) = pairing {
                target.check_before_send(self, key).await?;
            }
            focus_and_select_composer(&page, expected_staged_draft.unwrap_or(""), &staged.url)
                .await?;
            page.execute(InsertTextParams::new(prompt))
                .await
                .context("insert prompt into visible browser composer")?;
        }
        let baseline = wait_for_prompt_staged(&page, prompt, &needles).await?;

        let readiness = wait_for_send_control(&page).await?;
        if let Some(target) = pairing {
            target.check_before_send(self, key).await?;
        }
        if self.page(key).await?.target_id() != page.target_id() {
            bail!("browser surface changed before prompt submission");
        }
        // Waiting for controls must not grant permission to send a draft that
        // a human changed in the meantime (or submit a manual send twice).
        // CCCC sends text only, so an attachment here is part of an existing draft.
        let before_send = inspect_submission(&page, prompt, &needles).await?;
        if before_send.url != staged.url
            || before_send.echo_found
            || !before_send.composer_exact
            || composer_has_attachments(&page).await?
        {
            return Ok(self
                .classify_deferred_submission(
                    key,
                    &page,
                    SubmissionAttempt {
                        prompt,
                        needles: &needles,
                        input: &composer.descriptor,
                        action: "",
                        baseline: &baseline,
                    },
                    "staged_draft_changed",
                )
                .await);
        }
        match readiness {
            SendReadiness::Ready(candidate) => {
                // Activate the validated control in its own document. Native
                // pointer dispatch can acknowledge without delivering a click
                // to a background window. This still uses the page's normal
                // click/form handlers, exactly once; it is not a retry path.
                let activation =
                    activate_send_control(&page, Some(&candidate), prompt, &needles, &staged.url)
                        .await;
                if matches!(&activation, Ok(result) if !result.invoked) {
                    return Ok(self
                        .classify_deferred_submission(
                            key,
                            &page,
                            SubmissionAttempt {
                                prompt,
                                needles: &needles,
                                input: &composer.descriptor,
                                action: "",
                                baseline: &baseline,
                            },
                            "send_control_changed",
                        )
                        .await);
                }
                let action = match activation {
                    Ok(result) if result.error.is_empty() => result.action,
                    _ => format!("{}:dom_click:dispatch_unknown", candidate.descriptor),
                };
                Ok(self
                    .verify_attempt(
                        key,
                        &page,
                        SubmissionAttempt {
                            prompt,
                            needles: &needles,
                            input: &composer.descriptor,
                            action: &action,
                            baseline: &baseline,
                        },
                    )
                    .await)
            }
            SendReadiness::Deferred(probe) => Ok(self
                .classify_deferred_submission(
                    key,
                    &page,
                    SubmissionAttempt {
                        prompt,
                        needles: &needles,
                        input: &composer.descriptor,
                        action: &probe.descriptor,
                        baseline: &baseline,
                    },
                    "send_control_deferred",
                )
                .await),
            SendReadiness::Missing(probe) => {
                let request_submit =
                    activate_send_control(&page, None, prompt, &needles, &staged.url).await;
                match request_submit {
                    Ok(result) if result.unsafe_state => Ok(self
                        .classify_deferred_submission(
                            key,
                            &page,
                            SubmissionAttempt {
                                prompt,
                                needles: &needles,
                                input: &composer.descriptor,
                                action: &result.action,
                                baseline: &baseline,
                            },
                            "send_control_deferred",
                        )
                        .await),
                    Ok(result) if result.invoked => {
                        let action = if result.error.is_empty() {
                            result.action
                        } else {
                            format!("{}:dispatch_unknown", result.action)
                        };
                        Ok(self
                            .verify_attempt(
                                key,
                                &page,
                                SubmissionAttempt {
                                    prompt,
                                    needles: &needles,
                                    input: &composer.descriptor,
                                    action: &action,
                                    baseline: &baseline,
                                },
                            )
                            .await)
                    }
                    Ok(_) if probe.running || probe.stop_visible => Ok(self
                        .classify_deferred_submission(
                            key,
                            &page,
                            SubmissionAttempt {
                                prompt,
                                needles: &needles,
                                input: &composer.descriptor,
                                action: &probe.descriptor,
                                baseline: &baseline,
                            },
                            "send_control_deferred",
                        )
                        .await),
                    Ok(_) => {
                        let action = "keyboard:Enter";
                        let press = match page.find_element(COMPOSER_SELECTOR).await {
                            Ok(input) => input.press_key("Enter").await.map(|_| ()),
                            Err(error) => Err(error),
                        };
                        let action = if press.is_ok() {
                            action.to_owned()
                        } else {
                            format!("{action}:dispatch_unknown")
                        };
                        Ok(self
                            .verify_attempt(
                                key,
                                &page,
                                SubmissionAttempt {
                                    prompt,
                                    needles: &needles,
                                    input: &composer.descriptor,
                                    action: &action,
                                    baseline: &baseline,
                                },
                            )
                            .await)
                    }
                    Err(_) => Ok(self
                        .verify_attempt(
                            key,
                            &page,
                            SubmissionAttempt {
                                prompt,
                                needles: &needles,
                                input: &composer.descriptor,
                                action: "form.requestSubmit:dispatch_unknown",
                                baseline: &baseline,
                            },
                        )
                        .await),
                }
            }
        }
    }

    async fn classify_deferred_submission(
        &self,
        key: &str,
        page: &Page,
        attempt: SubmissionAttempt<'_>,
        deferred_evidence: &str,
    ) -> PromptSubmissionOutcome {
        let observed = match inspect_submission(page, attempt.prompt, attempt.needles).await {
            Ok(observed) => observed,
            Err(error) => {
                tracing::debug!(%error, "failed to recheck a deferred browser submission");
                self.record_page_state(key, page).await;
                return PromptSubmissionOutcome::Ambiguous(evidence(
                    false,
                    attempt.action,
                    "deferred_state_unverifiable",
                    attempt.input,
                    attempt.baseline,
                    attempt.baseline,
                ));
            }
        };
        self.record_page_state(key, page).await;
        if observed.echo_found {
            return PromptSubmissionOutcome::Verified(evidence(
                true,
                attempt.action,
                "message_echo",
                attempt.input,
                attempt.baseline,
                &observed,
            ));
        }
        if let Some(submission_evidence) = weak_submission_evidence(attempt.baseline, &observed) {
            return PromptSubmissionOutcome::Ambiguous(evidence(
                false,
                attempt.action,
                submission_evidence,
                attempt.input,
                attempt.baseline,
                &observed,
            ));
        }
        PromptSubmissionOutcome::Deferred(evidence(
            false,
            attempt.action,
            deferred_evidence,
            attempt.input,
            attempt.baseline,
            &observed,
        ))
    }

    async fn verify_attempt(
        &self,
        key: &str,
        page: &Page,
        attempt: SubmissionAttempt<'_>,
    ) -> PromptSubmissionOutcome {
        let SubmissionAttempt {
            prompt,
            needles,
            input,
            action,
            baseline,
        } = attempt;
        let deadline = Instant::now() + SUBMISSION_EVIDENCE_TIMEOUT;
        let mut latest = baseline.clone();
        let mut weak_evidence = None;
        loop {
            match inspect_submission(page, prompt, needles).await {
                Ok(snapshot) => {
                    if snapshot.echo_found {
                        self.record_page_state(key, page).await;
                        return PromptSubmissionOutcome::Verified(evidence(
                            true,
                            action,
                            "message_echo",
                            input,
                            baseline,
                            &snapshot,
                        ));
                    }
                    weak_evidence = weak_submission_evidence(baseline, &snapshot)
                        .map(str::to_owned)
                        .or(weak_evidence);
                    latest = snapshot;
                }
                Err(error) => {
                    tracing::debug!(%error, "failed to inspect browser submission evidence");
                }
            }
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
        self.record_page_state(key, page).await;
        PromptSubmissionOutcome::Ambiguous(evidence(
            false,
            action,
            weak_evidence
                .as_deref()
                .unwrap_or("submission_verification_ambiguous"),
            input,
            baseline,
            &latest,
        ))
    }

    async fn page(&self, key: &str) -> Result<Page> {
        self.sessions
            .lock()
            .await
            .get(key)
            .map(|session| session.page.clone())
            .context("browser surface is not active")
    }

    pub(crate) async fn navigate_to_url(&self, key: &str, target_url: &str) -> Result<String> {
        let page = self.page(key).await?;
        let current = page.url().await?.unwrap_or_default();
        if !same_page(&current, target_url) {
            goto_dom_content_loaded(&page, target_url).await?;
        }
        let observed = page.url().await?.unwrap_or_default();
        self.record_page_state(key, &page).await;
        Ok(observed)
    }

    pub(crate) async fn align_chatgpt_conversation_target(
        &self,
        key: &str,
        target_url: &str,
        timeout: Duration,
    ) -> Result<String> {
        let expected = normalized_chatgpt_conversation_url(target_url).ok_or_else(|| {
            anyhow::anyhow!(
                "{BOUND_CONVERSATION_ERROR_MARKER} saved ChatGPT conversation URL is provisional or invalid"
            )
        })?;
        let page = self.page(key).await?;
        let current = page.url().await?.unwrap_or_default();
        if conversation_target_matches(&expected, &current) {
            self.record_page_state(key, &page).await;
            return Ok(expected);
        }
        goto_dom_content_loaded(&page, &expected).await?;
        let deadline = Instant::now() + timeout;
        let mut consecutive = 0_u8;
        loop {
            let observed = page.url().await?.unwrap_or_default();
            if conversation_target_matches(&expected, &observed) {
                consecutive += 1;
                if consecutive >= 2 {
                    self.record_page_state(key, &page).await;
                    return Ok(expected);
                }
            } else {
                consecutive = 0;
            }
            if Instant::now() >= deadline {
                self.record_page_state(key, &page).await;
                bail!("{BOUND_CONVERSATION_ERROR_MARKER} expected={expected} observed={observed}");
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    pub(crate) async fn wait_for_conversation_url(
        &self,
        key: &str,
        target_url: &str,
        timeout: Duration,
    ) -> Result<Option<String>> {
        let page = self.page(key).await?;
        let deadline = Instant::now() + timeout;
        let mut candidate = None::<String>;
        let mut consecutive = 0_u8;
        loop {
            let current = page.url().await?.unwrap_or_default();
            if let Some(conversation_url) = conversation_url_for_target(target_url, &current) {
                if timeout.is_zero() {
                    self.record_page_state(key, &page).await;
                    return Ok(Some(conversation_url));
                }
                if candidate.as_deref() == Some(conversation_url.as_str()) {
                    consecutive += 1;
                } else {
                    candidate = Some(conversation_url);
                    consecutive = 1;
                }
                if consecutive >= 2 {
                    self.record_page_state(key, &page).await;
                    return Ok(candidate);
                }
            } else {
                candidate = None;
                consecutive = 0;
            }
            if Instant::now() >= deadline {
                self.record_page_state(key, &page).await;
                return Ok(None);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    pub(crate) async fn prompt_readiness(&self, key: &str) -> Result<Value> {
        let page = self.page(key).await?;
        let readiness = Self::inspect_prompt_readiness(&page).await;
        let snapshot = match &readiness {
            Ok(value) => value.clone(),
            Err(_) => json!({
                "ready":false,"login_required":false,"verification_required":false,
                "state":"inspection_failed","checked_at":cccc_contracts::utc_now(),
                "message":"The browser page could not be inspected. Check again without reloading the conversation."
            }),
        };
        // An explicit failed check must invalidate the old successful snapshot,
        // otherwise the next cached GET would immediately resurrect "ready".
        self.record_prompt_readiness(key, &page, &snapshot).await;
        readiness
    }

    async fn inspect_prompt_readiness(page: &Page) -> Result<Value> {
        let url = page.url().await?.unwrap_or_default();
        // A new window may still be waiting for response headers. It cannot
        // contain a composer, and evaluating JS there can wait for navigation.
        let loading = matches!(url.as_str(), "" | "about:blank");
        let candidate = if loading {
            ComposerCandidate::default()
        } else {
            page.evaluate(format!(
                "({SELECT_COMPOSER_SCRIPT})('mark', {COMPOSER_ATTACHMENTS_SCRIPT})"
            ))
            .await
            .context("inspect visible browser composer")?
            .into_value::<ComposerCandidate>()
            .context("decode visible browser composer")?
        };
        let ready = !candidate.selector.is_empty();
        // Preview must also respect generation on a page with a locked or
        // ambiguous composer. The submission probe detects its Stop control.
        let snapshot = if ready || candidate.draft_chars.is_some() {
            inspect_submission(page, "", &[]).await?
        } else {
            SubmissionSnapshot::default()
        };
        let readiness = json!({
            "ready":ready,
            "composer_chars":candidate.draft_chars.unwrap_or(snapshot.composer_chars),
            "composer_has_attachments":candidate.draft_attachments || (!loading && composer_has_attachments(page).await?),
            "running":snapshot.running,
            "login_required":candidate.login_required,
            "verification_required":candidate.verification_required,
            "state":if loading {"loading"} else if candidate.verification_required {"verification_required"}
                else if candidate.login_required {"sign_in_required"} else if ready {"ready"} else {"page_not_ready"},
            "tab_url":url,
            "input_selector":candidate.descriptor,
            "checked_at":cccc_contracts::utc_now(),
            "message":if loading {
                "Browser page is loading. Delivery is waiting."
            } else if candidate.verification_required {
                "Complete the website's security verification in this browser. Delivery is waiting."
            } else if ready {
                "Browser model composer is ready."
            } else if candidate.login_required {
                "Sign in using the shared ChatGPT browser."
            } else {
                "The conversation input is not available yet. Check the page before retrying."
            }
        });
        Ok(readiness)
    }

    async fn record_prompt_readiness(&self, key: &str, page: &Page, readiness: &Value) {
        let mut sessions = self.sessions.lock().await;
        let Some(session) = sessions.get_mut(key) else {
            return;
        };
        if session.page.target_id() != page.target_id() {
            return;
        }
        if let Some(url) = readiness["tab_url"].as_str() {
            session.url = url.to_owned();
        }
        if let Some(metadata) = session.metadata.as_object_mut() {
            metadata.insert("prompt_readiness".into(), readiness.clone());
        }
        session.updated_at = cccc_contracts::utc_now();
    }

    async fn record_page_state(&self, key: &str, page: &Page) {
        let url = page.url().await.ok().flatten();
        let mut sessions = self.sessions.lock().await;
        let Some(session) = sessions.get_mut(key) else {
            return;
        };
        if session.page.target_id() != page.target_id() {
            return;
        }
        if let Some(url) = url {
            session.url = url;
        }
        session.updated_at = cccc_contracts::utc_now();
    }
}

// Keep the early recovery inspection and final replacement check identical.
fn recoverable_staged_draft(target_url: &str, snapshot: &SubmissionSnapshot) -> bool {
    same_page(&snapshot.url, target_url)
        && snapshot.user_message_count == 0
        && !snapshot.echo_found
        && !snapshot.running
        && !snapshot.stop_visible
        && snapshot.composer_exact
}

fn same_page(left: &str, right: &str) -> bool {
    let Ok(mut left) = reqwest::Url::parse(left) else {
        return false;
    };
    let Ok(mut right) = reqwest::Url::parse(right) else {
        return false;
    };
    left.set_query(None);
    left.set_fragment(None);
    right.set_query(None);
    right.set_fragment(None);
    left == right
}

async fn wait_for_composer(page: &Page) -> Result<ComposerCandidate> {
    let deadline = Instant::now() + COMPOSER_TIMEOUT;
    let mut last_error = None;
    loop {
        match page
            .evaluate(format!(
                "({SELECT_COMPOSER_SCRIPT})('claim', {COMPOSER_ATTACHMENTS_SCRIPT})"
            ))
            .await
        {
            Ok(value) => match value.into_value::<ComposerCandidate>() {
                Ok(candidate) if !candidate.selector.is_empty() => return Ok(candidate),
                Ok(_) => {}
                Err(error) => last_error = Some(error.to_string()),
            },
            Err(error) => last_error = Some(error.to_string()),
        }
        if Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
    bail!(
        "visible browser composer not found{}",
        last_error.map_or_else(String::new, |error| format!("; last_error={error}"))
    )
}

async fn focus_and_select_composer(page: &Page, expected: &str, url: &str) -> Result<()> {
    let focused = page
        .evaluate(format!(
            "({FOCUS_AND_SELECT_SCRIPT})({}, {SELECT_COMPOSER_SCRIPT}, {COMPOSER_ATTACHMENTS_SCRIPT})",
            json!({"expected": expected, "url": url})
        ))
        .await
        .context("focus visible browser composer")?
        .into_value::<bool>()
        .context("decode browser composer focus result")?;
    if !focused {
        bail!("visible browser composer disappeared before prompt insertion");
    }
    Ok(())
}

async fn wait_for_prompt_staged(
    page: &Page,
    prompt: &str,
    needles: &[String],
) -> Result<SubmissionSnapshot> {
    let deadline = Instant::now() + PROMPT_STAGING_TIMEOUT;
    loop {
        let snapshot = inspect_submission(page, prompt, needles).await?;
        if snapshot.composer_exact {
            return Ok(snapshot);
        }
        if Instant::now() >= deadline {
            bail!(
                "browser prompt insertion did not stick; composer_chars={}",
                snapshot.composer_chars
            );
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn wait_for_send_control(page: &Page) -> Result<SendReadiness> {
    let deadline = Instant::now() + SEND_CONTROL_TIMEOUT;
    let mut stable_descriptor = String::new();
    let mut stable_point = None;
    let mut stable_since = Instant::now();
    let mut stop_only_since = None;
    loop {
        let probe = inspect_send_control(page).await?;
        if !probe.selector.is_empty() {
            if probe.descriptor != stable_descriptor || probe.point != stable_point {
                stable_descriptor.clone_from(&probe.descriptor);
                stable_point = probe.point;
                stable_since = Instant::now();
            } else if stable_since.elapsed() >= SEND_STABILITY_INTERVAL {
                return Ok(SendReadiness::Ready(probe));
            }
        } else {
            stable_descriptor.clear();
            if (probe.running || probe.stop_visible) && probe.send_candidate_count == 0 {
                let since = stop_only_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= SEND_STABILITY_INTERVAL {
                    return Ok(SendReadiness::Deferred(probe));
                }
            } else {
                stop_only_since = None;
            }
        }
        if Instant::now() >= deadline {
            return if probe.running || probe.stop_visible || probe.send_candidate_count > 0 {
                Ok(SendReadiness::Deferred(probe))
            } else {
                Ok(SendReadiness::Missing(probe))
            };
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn inspect_send_control(page: &Page) -> Result<SendProbe> {
    page.evaluate(format!("({SELECT_SEND_CONTROL_SCRIPT})()"))
        .await
        .context("inspect browser composer send control")?
        .into_value::<SendProbe>()
        .context("decode browser composer send control")
}

async fn activate_send_control(
    page: &Page,
    candidate: Option<&SendProbe>,
    prompt: &str,
    needles: &[String],
    url: &str,
) -> Result<RequestSubmitResult> {
    let payload = json!({
        "prompt":prompt, "needles":needles, "url":url,
        "descriptor":candidate.map(|button| &button.descriptor)
    });
    let messages = super::chatgpt_dom::MESSAGES_SCRIPT;
    // Reuse the same receipt, draft and visible-control predicates. All final
    // checks and activation run in one JS task, so a draft edit, manual send,
    // navigation or disabled/covered button cannot slip between CDP calls.
    page.evaluate(format!(
        r#"(() => {{
            const payload = {payload};
            const blocked = {{action:'', invoked:false, unsafe_state:true, error:''}};
            const hasAttachments = {COMPOSER_ATTACHMENTS_SCRIPT};
            if (!({SELECT_COMPOSER_SCRIPT})('verify', hasAttachments)) return blocked;
            const state = ({INSPECT_SUBMISSION_SCRIPT})(payload, ({messages})());
            if (state.url !== payload.url || state.echo_found || state.running || !state.composer_exact) return blocked;
            if (hasAttachments()) return blocked;
            if (payload.descriptor === null) return ({REQUEST_SUBMIT_SCRIPT})();
            const current = ({SELECT_SEND_CONTROL_SCRIPT})();
            if (!current.selector || current.descriptor !== payload.descriptor) return blocked;
            const button = document.querySelector(current.selector);
            if (!(button instanceof HTMLElement)) return blocked;
            const result = {{action:current.descriptor + ':dom_click', invoked:true, unsafe_state:false, error:''}};
            try {{ button.click(); }} catch (error) {{ result.error = String(error || ''); }}
            return result;
        }})()"#,
    ))
    .await
    .context("activate verified browser send control")?
    .into_value::<RequestSubmitResult>()
    .context("decode browser send activation")
}

async fn inspect_submission(
    page: &Page,
    prompt: &str,
    needles: &[String],
) -> Result<SubmissionSnapshot> {
    let payload = serde_json::to_string(&json!({"prompt":prompt,"needles":needles}))?;
    page.evaluate(super::chatgpt_dom::with_messages(
        INSPECT_SUBMISSION_SCRIPT,
        &payload,
    ))
    .await
    .context("inspect browser prompt submission")?
    .into_value::<SubmissionSnapshot>()
    .context("decode browser prompt submission state")
}

fn weak_submission_evidence(
    baseline: &SubmissionSnapshot,
    current: &SubmissionSnapshot,
) -> Option<&'static str> {
    if conversation_route_changed(&baseline.url, &current.url) {
        return Some("conversation_url_changed");
    }
    if baseline.composer_contains_prompt && !current.composer_contains_prompt {
        return Some("composer_cleared");
    }
    if !baseline.running && current.running {
        return Some("generation_started");
    }
    None
}

fn conversation_route_changed(before: &str, after: &str) -> bool {
    if before == after {
        return false;
    }
    reqwest::Url::parse(after)
        .ok()
        .and_then(|url| conversation_route_id(&url))
        .is_some_and(|id| !provisional_conversation_id(&id))
}

fn conversation_url_for_target(target: &str, current: &str) -> Option<String> {
    let target = reqwest::Url::parse(target).ok()?;
    let mut current = reqwest::Url::parse(current).ok()?;
    if target.scheme() != current.scheme()
        || target.host_str() != current.host_str()
        || target.port_or_known_default() != current.port_or_known_default()
    {
        return None;
    }
    let conversation_id = conversation_route_id(&current)?;
    if provisional_conversation_id(&conversation_id) || current.path() == target.path() {
        return None;
    }
    current.set_query(None);
    current.set_fragment(None);
    Some(current.to_string())
}

pub(crate) fn is_chatgpt_url(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|url| {
        url.host_str().is_some_and(|host| {
            let host = host.trim_end_matches('.').to_ascii_lowercase();
            host == "chatgpt.com" || host.ends_with(".chatgpt.com")
        })
    })
}

pub(crate) fn has_chatgpt_conversation_route(value: &str) -> bool {
    if !is_chatgpt_url(value) {
        return false;
    }
    reqwest::Url::parse(value)
        .ok()
        .and_then(|url| chatgpt_conversation_id(&url))
        .is_some()
}

pub(crate) fn normalized_chatgpt_conversation_url(value: &str) -> Option<String> {
    if !is_chatgpt_url(value) {
        return None;
    }
    let mut url = reqwest::Url::parse(value).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    let conversation_id = chatgpt_conversation_id(&url)?;
    if provisional_conversation_id(&conversation_id) {
        return None;
    }
    url.set_query(None);
    url.set_fragment(None);
    Some(url.to_string())
}

fn chatgpt_conversation_identity(value: &str) -> Option<(String, Option<u16>, String)> {
    let normalized = normalized_chatgpt_conversation_url(value)?;
    let url = reqwest::Url::parse(&normalized).ok()?;
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    Some((
        url.host_str()?.to_owned(),
        url.port(),
        chatgpt_conversation_id(&url)?,
    ))
}

pub(crate) fn conversation_target_matches(expected: &str, observed: &str) -> bool {
    if let (Some(expected), Some(observed)) = (
        chatgpt_conversation_identity(expected),
        chatgpt_conversation_identity(observed),
    ) {
        return expected == observed;
    }
    normalized_chatgpt_conversation_url(expected)
        .zip(normalized_chatgpt_conversation_url(observed))
        .is_some_and(|(expected, observed)| expected == observed)
}

fn conversation_route_id(url: &reqwest::Url) -> Option<String> {
    let segments = url.path_segments()?.collect::<Vec<_>>();
    segments.windows(2).find_map(|pair| {
        (matches!(pair[0], "c" | "chat" | "app") && !pair[1].is_empty()).then(|| pair[1].to_owned())
    })
}

fn chatgpt_conversation_id(url: &reqwest::Url) -> Option<String> {
    let segments = url.path_segments()?.collect::<Vec<_>>();
    segments
        .windows(2)
        .find_map(|pair| (pair[0] == "c" && !pair[1].is_empty()).then(|| pair[1].to_owned()))
}

pub(super) fn provisional_conversation_id(value: &str) -> bool {
    let value = value.trim().to_ascii_uppercase();
    value.starts_with("WEB:")
        || value.starts_with("WEB%3A")
        || value.starts_with("LOCAL-CHATGPT:")
        || value.starts_with("LOCAL-CHATGPT%3A")
}

fn submission_needles(prompt: &str) -> Vec<String> {
    // One complete transport header identifies the batch, its source events
    // and Actor. An event list or shared prose prefix alone is not a receipt.
    let receipt = prompt
        .lines()
        .find(|line| line.starts_with("[cccc] Browser batch "))
        .unwrap_or(prompt);
    let normalized = receipt.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return Vec::new();
    }
    vec![normalized]
}

fn evidence(
    submitted: bool,
    action: &str,
    submission_evidence: &str,
    input: &str,
    baseline: &SubmissionSnapshot,
    current: &SubmissionSnapshot,
) -> Value {
    json!({
        "submitted":submitted,
        "input_selector":input,
        "send_selector":action,
        "submission_evidence":submission_evidence,
        "tab_url":current.url,
        "baseline":baseline,
        "observed":current
    })
}

pub(super) const SELECT_COMPOSER_SCRIPT: &str = r#"(mode = 'mark', hasAttachments) => {
    const markerName = 'data-cccc-web-model-composer';
    const markerValue = 'cccc-web-model-composer';
    const check = mode === 'check' || mode === 'verify';
    const chatGptHost = /(^|\.)chatgpt\.com$/.test(location.hostname)
        || ['chat.openai.com', 'auth.openai.com'].includes(location.hostname);
    if (check && !chatGptHost) return true;
    if (!check) document.querySelectorAll(`[${markerName}]`).forEach(node => node.removeAttribute(markerName));
    const visible = node => {
        if (!node || node.closest('[aria-hidden="true"], [inert]')) return false;
        const rect = node.getBoundingClientRect();
        const style = getComputedStyle(node);
        return rect.width >= 16 && rect.height >= 16
            && rect.bottom > 0 && rect.right > 0
            && rect.top < innerHeight && rect.left < innerWidth
            && style.display !== 'none' && style.visibility !== 'hidden'
            && Number.parseFloat(style.opacity || '1') > 0.01;
    };
    // A provider challenge page is not a composer. Ordinary background challenge
    // scripts do not imply that the user is being asked to complete verification.
    if (document.querySelector('script[src*="/challenge-platform/"][src*="/orchestrate/chl_page/"]')) {
        if (check) return false;
        return { selector: '', descriptor: '', verification_required: true };
    }
    // ChatGPT exposes a guest composer too; its presence does not prove sign-in.
    if (location.hostname === 'auth.openai.com'
        || /^(chatgpt\.com|chat\.openai\.com)$/.test(location.hostname)
            && /^\/auth\/(login|signup)(\/|$)/.test(location.pathname || '')
        || Array.from(document.querySelectorAll('[data-testid="login-button"], a[href^="/auth/login"]')).some(visible)) {
        if (check) return false;
        return { selector: '', descriptor: '', login_required: true };
    }
    const editor = node => {
        if (!visible(node)) return false;
        if (chatGptHost && node.closest('dialog, [role="dialog"], [role="alertdialog"], [aria-modal="true"], search, [role="search"], [role="searchbox"], [hidden]')) return false;
        if (node instanceof HTMLTextAreaElement || node instanceof HTMLInputElement) {
            const type = String(node.type || 'text').toLowerCase();
            return !/password|search|email|url|number|tel|file|hidden|checkbox|radio|submit|button|reset/.test(type);
        }
        return node.isContentEditable || node.getAttribute('contenteditable') === 'true';
    };
    const label = node => [
        node.getAttribute('aria-label') || '', node.getAttribute('placeholder') || '',
        node.getAttribute('name') || '', node.id || '', node.getAttribute('data-testid') || '',
        node.className || ''
    ].join(' ').toLowerCase();
    const score = node => {
        const rect = node.getBoundingClientRect();
        const text = label(node);
        let value = 0;
        if (node.id === 'prompt-textarea') value += 240;
        if (String(node.className || '').includes('ProseMirror')) value += 180;
        if (/prompt|message|ask|chat|query|composer/.test(text)) value += 120;
        if (node.isContentEditable || node.getAttribute('contenteditable') === 'true') value += 70;
        if (node.getAttribute('role') === 'textbox') value += 45;
        if (node.closest('form')) value += 55;
        if (node.closest('main')) value += 25;
        if (document.activeElement === node) value += 30;
        if (/fallback|search|filter/.test(text)) value -= 220;
        if (rect.width >= 260 && rect.height >= 26) value += 40;
        value += Math.min(100, Math.max(0, rect.width * rect.height / 3000));
        value += Math.max(0, rect.top / 20);
        return value;
    };
    const nodes = [];
    const seen = new Set();
    const add = node => {
        if (!node || seen.has(node)) return;
        seen.add(node);
        nodes.push(node);
    };
    // ChatGPT's landing/auth pages contain unrelated editable fields. Only its
    // conversation composer is a delivery target; generic inputs are not.
    const selectors = chatGptHost ? [
        '#prompt-textarea',
        'form[data-chatgpt-composer] [data-composer-markdown][role="textbox"][contenteditable="true"]',
        'main form[data-thread-find-composer][data-composer-placement] [data-composer-body] div.ProseMirror[data-composer-markdown][role="textbox"][contenteditable="true"]:not(aside *, [role="complementary"] *)'
    ] : [
        '.ProseMirror', '#prompt-textarea', '[contenteditable="true"][data-virtualkeyboard="true"]',
        '[role="textbox"][contenteditable="true"]', 'textarea[data-id="prompt-textarea"]',
        'textarea[name="prompt-textarea"]', 'textarea[placeholder*="Send a message"]',
        'textarea[aria-label*="Chat"]', 'main [contenteditable="true"]', 'main textarea',
        '[contenteditable="true"]', 'textarea', 'input'
    ];
    for (const selector of selectors) {
        try { document.querySelectorAll(selector).forEach(add); } catch (_) {}
    }
    const editors = nodes.filter(editor);
    const candidates = editors.filter(node => !node.disabled && !node.readOnly && (!chatGptHost ||
        (!node.matches(':disabled, [disabled], [readonly]') &&
         !node.closest('[aria-disabled="true"], [aria-readonly="true"], fieldset[disabled]'))));
    if (chatGptHost && editors.length && (editors.length > 1 || !candidates.length)) {
        // Preview can navigate even when sending is blocked. A locked editor
        // can still have a draft; never let navigation discard it.
        const read = node => 'value' in node ? node.value : node.innerText || node.textContent;
        const others = candidates.length === 1 ? editors.filter(node => node !== candidates[0]) : editors;
        const chars = others.reduce((n, node) => n + String(read(node) || '').replace(/\s+/g, ' ').trim().length, 0);
        const files = others.some(node => hasAttachments?.(node));
        if (candidates.length !== 1 || chars || files) {
            return check ? false : { selector: '', descriptor: '', draft_chars: chars, draft_attachments: files };
        }
    }
    const best = chatGptHost ? candidates[0] : candidates.sort((left, right) => score(right) - score(left))[0];
    // A readiness poll can mark a replacement node. Remember the actual node
    // and its form for the current attempt without retaining detached editors.
    const owner = Symbol.for(markerName);
    if (check) return !!best && best === document.querySelector(`[${markerName}="${markerValue}"]`)
        && (mode === 'check' || document[owner]?.get(best) === best.closest('form'));
    if (!best) return { selector: '', descriptor: '' };
    if (chatGptHost && mode === 'claim') document[owner] = new WeakMap([[best, best.closest('form')]]);
    best.setAttribute(markerName, markerValue);
    const descriptor = [best.tagName.toLowerCase(), best.id ? `#${best.id}` : '',
        best.getAttribute('role') ? `[role=${best.getAttribute('role')}]` : '',
        best.isContentEditable ? '[contenteditable=true]' : ''].join('');
    return { selector: `[${markerName}="${markerValue}"]`, descriptor };
}"#;

const FOCUS_AND_SELECT_SCRIPT: &str = r#"({expected, url}, select, hasAttachments) => {
    const input = document.querySelector('[data-cccc-web-model-composer="cccc-web-model-composer"]');
    if (!input || location.href !== url || !select('verify', hasAttachments)) return false;
    input.focus();
    // Focus handlers can replace the editor, fill a draft or attach a file.
    const normalize = text => String(text || '').replace(/\s+/g, ' ').trim();
    const text = 'value' in input ? input.value : input.innerText || input.textContent;
    if (document.activeElement !== input || location.href !== url || !select('verify', hasAttachments)
        || hasAttachments() || normalize(text) !== normalize(expected)) return false;
    if (input instanceof HTMLTextAreaElement || input instanceof HTMLInputElement) {
        input.setSelectionRange(0, String(input.value || '').length);
    } else {
        const range = document.createRange();
        range.selectNodeContents(input);
        const selection = getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
    }
    return document.activeElement === input;
}"#;

const SELECT_SEND_CONTROL_SCRIPT: &str = r#"() => {
    const input = document.querySelector('[data-cccc-web-model-composer="cccc-web-model-composer"]');
    const markerName = 'data-cccc-web-model-send';
    const markerValue = 'cccc-web-model-send';
    document.querySelectorAll(`[${markerName}]`).forEach(node => node.removeAttribute(markerName));
    const visible = node => {
        if (!node || node.closest('[aria-hidden="true"], [inert]')) return false;
        const rect = node.getBoundingClientRect();
        const style = getComputedStyle(node);
        return rect.width >= 8 && rect.height >= 8 && style.display !== 'none'
            && style.visibility !== 'hidden' && Number.parseFloat(style.opacity || '1') > 0.01;
    };
    const disabled = node => Boolean(node.disabled)
        || String(node.getAttribute('aria-disabled') || '').toLowerCase() === 'true';
    const label = node => [node.getAttribute('aria-label') || '', node.getAttribute('title') || '',
        node.getAttribute('data-testid') || '', node.id || '', node.className || '',
        node.innerText || node.textContent || ''].join(' ').replace(/\s+/g, ' ').trim().toLowerCase();
    const stop = node => /\bstop\b|停止|中止|cancel generation|interrupt/.test(label(node));
    const unsafe = node => stop(node)
        || /retry|signin|sign in|log in|login|voice|dictat|microphone|attach|upload|google|microsoft|apple/.test(label(node));
    const sendLike = node => {
        const text = label(node);
        return node.id === 'composer-submit-button'
            || /(^|[-_])send([-_]|$)/.test(String(node.getAttribute('data-testid') || '').toLowerCase())
            || node.getAttribute('type') === 'submit'
            || /\bsend\b|\bsubmit\b|发送|送信/.test(text);
    };
    const allButtons = Array.from(document.querySelectorAll('button, [role="button"]')).filter(visible);
    const running = allButtons.some(stop);
    let root = input?.closest('form')
        || input?.closest('[data-testid*="composer" i], [class*="composer" i]')
        || null;
    if (!root && input) {
        let parent = input.parentElement;
        for (let depth = 0; parent && depth < 6; depth += 1, parent = parent.parentElement) {
            if (parent.querySelector('button, [role="button"]')) { root = parent; break; }
        }
    }
    const buttons = root ? Array.from(root.querySelectorAll('button, [role="button"]')).filter(visible) : [];
    const sendCandidates = buttons.filter(node => sendLike(node) && !unsafe(node));
    const enabled = sendCandidates.filter(node => !disabled(node));
    const score = node => {
        const text = label(node);
        let value = 0;
        if (node.id === 'composer-submit-button') value += 220;
        if (String(node.getAttribute('data-testid') || '').toLowerCase() === 'send-button') value += 220;
        if (node.getAttribute('type') === 'submit') value += 80;
        if (/send prompt|发送|送信/.test(text)) value += 130;
        if (/\bsend\b|\bsubmit\b/.test(text)) value += 80;
        return value;
    };
    const best = enabled.sort((left, right) => score(right) - score(left))[0];
    if (!best || running) return {
        selector: '', descriptor: '', running, stop_visible: running,
        send_candidate_count: sendCandidates.length
    };
    let rect = best.getBoundingClientRect();
    if (rect.top < 0 || rect.left < 0 || rect.bottom > innerHeight || rect.right > innerWidth) {
        best.scrollIntoView({block:'nearest', inline:'nearest', behavior:'instant'});
        rect = best.getBoundingClientRect();
    }
    const point = {x:rect.left + rect.width / 2, y:rect.top + rect.height / 2};
    const hit = document.elementFromPoint(point.x, point.y);
    if (!hit || (hit !== best && !best.contains(hit))) return {
        selector:'', descriptor:'', running, stop_visible:running,
        send_candidate_count:sendCandidates.length
    };
    best.setAttribute(markerName, markerValue);
    const descriptor = best.id ? `#${best.id}`
        : best.getAttribute('data-testid') ? `[data-testid=${best.getAttribute('data-testid')}]`
        : best.getAttribute('aria-label') ? `[aria-label=${best.getAttribute('aria-label')}]`
        : best.getAttribute('type') === 'submit' ? 'button[type=submit]' : 'composer:send-control';
    return {
        selector: `[${markerName}="${markerValue}"]`, descriptor, running,
        stop_visible: running, send_candidate_count: sendCandidates.length, point
    };
}"#;

const REQUEST_SUBMIT_SCRIPT: &str = r#"() => {
    const input = document.querySelector('[data-cccc-web-model-composer="cccc-web-model-composer"]');
    const form = input?.closest('form') || null;
    if (!form || typeof form.requestSubmit !== 'function') {
        return { action: '', invoked: false, unsafe_state: !input || document.activeElement !== input, error: '' };
    }
    const visible = node => {
        if (!node) return false;
        const rect = node.getBoundingClientRect();
        const style = getComputedStyle(node);
        return rect.width > 0 && rect.height > 0 && style.display !== 'none' && style.visibility !== 'hidden';
    };
    const label = node => [node.getAttribute('aria-label') || '', node.getAttribute('title') || '',
        node.getAttribute('data-testid') || '', node.id || '', node.innerText || node.textContent || '']
        .join(' ').replace(/\s+/g, ' ').trim().toLowerCase();
    const buttons = Array.from(form.querySelectorAll('button, [role="button"]')).filter(visible);
    if (buttons.some(node => /\bstop\b|停止|中止|cancel generation|interrupt/.test(label(node)))) {
        return { action: '', invoked: false, unsafe_state: true, error: '' };
    }
    const submit = buttons.find(node => !node.disabled
        && String(node.getAttribute('aria-disabled') || '').toLowerCase() !== 'true'
        && (node.getAttribute('type') === 'submit' || /\bsend\b|\bsubmit\b|发送|送信/.test(label(node))));
    try {
        form.requestSubmit(submit || undefined);
        return { action: submit ? 'form.requestSubmit:button' : 'form.requestSubmit', invoked: true, unsafe_state: false, error: '' };
    } catch (error) {
        return { action: 'form.requestSubmit', invoked: true, unsafe_state: false, error: String(error || '') };
    }
}"#;

const INSPECT_SUBMISSION_SCRIPT: &str = r#"(payload, messages) => {
    const normalize = value => String(value || '').replace(/\u00a0/g, ' ').replace(/\s+/g, ' ').trim();
    const expected = normalize(payload.prompt);
    const prefix = expected.slice(0, 160);
    const suffix = expected.slice(-120);
    const containsPrompt = text => {
        const actual = normalize(text);
        if (!actual || !expected) return false;
        if (actual.includes(expected)) return true;
        return Boolean(prefix && actual.includes(prefix)) && (expected.length <= 200 || Boolean(suffix && actual.includes(suffix)));
    };
    const visible = node => {
        if (!node || node.closest('[aria-hidden="true"], [inert]')) return false;
        const rect = node.getBoundingClientRect();
        const style = getComputedStyle(node);
        return rect.width > 0 && rect.height > 0 && style.display !== 'none'
            && style.visibility !== 'hidden' && Number.parseFloat(style.opacity || '1') > 0.01;
    };
    const editable = node => visible(node) && (
        ((node instanceof HTMLTextAreaElement || node instanceof HTMLInputElement) && !node.disabled && !node.readOnly)
        || node.isContentEditable || node.getAttribute('contenteditable') === 'true'
    );
    const read = node => normalize(('value' in node) ? node.value : (node.innerText || node.textContent || ''));
    const marked = document.querySelector('[data-cccc-web-model-composer="cccc-web-model-composer"]');
    const markedText = marked ? read(marked) : '';
    const composers = Array.from(new Set([
        ...(marked ? [marked] : []),
        ...document.querySelectorAll('main textarea, main [role="textbox"], main [contenteditable="true"]'),
        ...document.querySelectorAll('textarea, [role="textbox"], [contenteditable="true"]')
    ])).filter(editable);
    const composerTexts = composers.map(read).filter(Boolean);
    // Virtualized history can grow without a send, and assistants may quote a
    // pending batch. Only the exact receipt inside a user message proves it.
    const messageNodes = messages.filter(message => message.role === 'user').map(message => message.node);
    const needles = Array.isArray(payload.needles) ? payload.needles.map(normalize).filter(Boolean) : [];
    const echoFound = messageNodes.some(node => {
        const text = read(node);
        return needles.some(needle => {
            let at = text.indexOf(needle);
            while (at !== -1) {
                const end = at + needle.length;
                if ((at === 0 || /\s/.test(text[at - 1])) && (end === text.length || /\s/.test(text[end]))) return true;
                at = text.indexOf(needle, at + 1);
            }
            return false;
        });
    });
    const controls = Array.from(document.querySelectorAll('button, [role="button"]')).filter(visible);
    const label = node => [node.getAttribute('aria-label') || '', node.getAttribute('title') || '',
        node.getAttribute('data-testid') || '', node.id || '', node.innerText || node.textContent || '']
        .join(' ').replace(/\s+/g, ' ').trim().toLowerCase();
    const stopVisible = controls.some(node => /\bstop\b|停止|中止|cancel generation|interrupt/.test(label(node)));
    const safeSend = controls.filter(node => {
        const text = label(node);
        if (/\bstop\b|停止|中止|cancel|retry|signin|sign in|log in|login|voice|microphone|attach|upload/.test(text)) return false;
        return node.id === 'composer-submit-button'
            || /(^|[-_])send([-_]|$)/.test(String(node.getAttribute('data-testid') || '').toLowerCase())
            || node.getAttribute('type') === 'submit' || /\bsend\b|\bsubmit\b|发送|送信/.test(text);
    });
    return {
        url: location.href || '', echo_found: echoFound, running: stopVisible, stop_visible: stopVisible,
        composer_exact: Boolean(markedText && markedText === expected),
        composer_contains_prompt: composerTexts.some(containsPrompt), composer_chars: markedText.length,
        user_message_count: messageNodes.length,
        send_enabled_count: safeSend.filter(node => !node.disabled
            && String(node.getAttribute('aria-disabled') || '').toLowerCase() !== 'true').length
    };
}"#;

// An empty text box can still contain a user's pending file upload. Restrict
// previews to the composer, never earlier chat images.
pub(super) const COMPOSER_ATTACHMENTS_SCRIPT: &str = r#"(selected) => {
            if ([...document.querySelectorAll('input[type=file]')].some(e => e.files?.length)) return true;
            const composer = selected || document.querySelector('[data-cccc-web-model-composer="cccc-web-model-composer"]')
                || document.querySelector('#prompt-textarea');
            const root = composer?.closest('form')
                || composer?.closest('[data-testid*="composer" i], [class*="composer" i]');
            return !!root && [...root.querySelectorAll('[data-testid*="file-preview" i], [data-testid="attachment" i], [data-testid*="attachment-preview" i], [data-testid*="upload-preview" i], [class*="file-preview" i], [class*="attachment-preview" i], [class*="upload-preview" i], img[src^="blob:"]')]
                .some(e => e.getClientRects().length > 0);
        }"#;

pub(super) async fn composer_has_attachments(page: &Page) -> Result<bool> {
    page.evaluate(COMPOSER_ATTACHMENTS_SCRIPT)
        .await?
        .into_value::<bool>()
        .map_err(Into::into)
}

#[cfg(test)]
mod conversation_target_tests {
    use super::*;

    #[test]
    fn project_and_standalone_routes_match_by_conversation_id() {
        let standalone = "https://chatgpt.com/c/stable-id";
        let project = "https://chatgpt.com/g/g-p-example/c/stable-id";
        assert!(conversation_target_matches(standalone, project));
        assert!(conversation_target_matches(project, standalone));
        assert!(!conversation_target_matches(
            standalone,
            "https://chatgpt.com/g/g-p-example/c/other-id"
        ));
    }

    #[test]
    fn conversation_identity_keeps_origin_and_rejects_provisional_ids() {
        let stable = "https://chatgpt.com/c/stable-id";
        assert!(conversation_target_matches(
            stable,
            "https://chatgpt.com/g/g-p-example/c/stable-id?model=fixture#reply"
        ));
        for other in [
            "https://chat.openai.com/c/stable-id",
            "https://chatgpt.com:8443/c/stable-id",
            "https://user@chatgpt.com/c/stable-id",
            "http://chatgpt.com/c/stable-id",
            "https://chatgpt.com.example/c/stable-id",
            "https://chatgpt.com/",
        ] {
            assert!(!conversation_target_matches(stable, other), "{other}");
        }
        for id in [
            "WEB:pending",
            "WEB%3Apending",
            "local-chatgpt:pending",
            "local-chatgpt%3Apending",
        ] {
            let provisional = format!("https://chatgpt.com/c/{id}");
            assert!(normalized_chatgpt_conversation_url(&provisional).is_none());
            assert!(!conversation_target_matches(&provisional, &provisional));
        }
    }
}

#[cfg(test)]
mod readiness_tests {
    use super::*;

    #[tokio::test]
    async fn failed_page_inspection_invalidates_earlier_readiness() {
        if crate::system_browser_path().is_none() {
            return;
        }
        let Some(_chrome_guard) = crate::browser_surface::chrome_test_guard().await else {
            return;
        };
        let temp = tempfile::tempdir().expect("fixture");
        let (url, server) = super::super::browser_surface_tests::local_page(
            "<textarea id=prompt-textarea></textarea>",
        )
        .await;
        let surfaces = BrowserSurfaces::default();
        surfaces
            .open("inspection", &temp.path().join("profile"), &url, 800, 600)
            .await
            .expect("open");
        let page = surfaces.page("inspection").await.expect("page");
        assert_eq!(
            surfaces
                .prompt_readiness("inspection")
                .await
                .expect("ready")["ready"],
            true
        );
        page.evaluate("window.fixtureStyle=getComputedStyle;window.getComputedStyle=()=>{throw new Error('fixture inspection failure')}").await.expect("inspection failure");
        assert!(surfaces.prompt_readiness("inspection").await.is_err());
        let snapshot = surfaces.info("inspection").await;
        assert_eq!(
            snapshot["metadata"]["prompt_readiness"]["state"],
            "inspection_failed"
        );
        assert_eq!(
            snapshot["metadata"]["prompt_readiness"]["login_required"],
            false
        );
        page.evaluate("window.getComputedStyle=window.fixtureStyle")
            .await
            .expect("restore");
        assert_eq!(
            surfaces
                .prompt_readiness("inspection")
                .await
                .expect("recovered")["ready"],
            true
        );
        surfaces.close("inspection").await.expect("close");
        server.abort();
    }

    #[tokio::test]
    async fn current_chatgpt_composer_is_not_an_auth_or_search_input() {
        if crate::system_browser_path().is_none() {
            return;
        }
        let Some(_chrome_guard) = crate::browser_surface::chrome_test_guard().await else {
            return;
        };
        let temp = tempfile::tempdir().expect("fixture");
        let (url, server) = super::super::browser_surface_tests::local_page(
            r#"<main><input type=search><form data-chatgpt-composer><div data-composer-body><div class=ProseMirror data-composer-markdown role=textbox contenteditable=true style="width:400px;height:40px"></div></div><button type=button aria-label="Start Voice">Voice</button></form></main>"#,
        ).await;
        let manager = BrowserSurfaces::default();
        manager
            .open("current", &temp.path().join("profile"), &url, 800, 600)
            .await
            .expect("open");
        let page = manager.page("current").await.expect("page");
        let candidate = page
            .evaluate(format!(
                "(location => ({SELECT_COMPOSER_SCRIPT})())({{hostname:'chatgpt.com'}})"
            ))
            .await
            .expect("current composer")
            .into_value::<ComposerCandidate>()
            .expect("candidate");
        assert!(
            !candidate.selector.is_empty(),
            "current ChatGPT composer has no prompt-textarea id"
        );
        page.evaluate("document.querySelector('main').insertAdjacentHTML('afterbegin','<a href=\"/auth/login?returnTo=%2F\">Log in</a>')").await.expect("guest login control");
        let guest = manager
            .prompt_readiness("current")
            .await
            .expect("guest composer");
        assert_eq!(
            guest["ready"], false,
            "a guest composer must not admit deliveries"
        );
        assert_eq!(guest["login_required"], true);
        page.evaluate("document.querySelector('a').remove()")
            .await
            .expect("remove login");
        page.evaluate("document.querySelector('[contenteditable]').remove(); document.querySelector('form').insertAdjacentHTML('beforeend', '<textarea placeholder=Search></textarea>')").await.expect("unavailable composer");
        let search = page
            .evaluate(format!(
                "(location => ({SELECT_COMPOSER_SCRIPT})())({{hostname:'chatgpt.com'}})"
            ))
            .await
            .expect("search input")
            .into_value::<ComposerCandidate>()
            .expect("candidate");
        assert!(search.selector.is_empty());
        assert!(!search.login_required, "missing input is not missing login");
        page.evaluate("document.querySelector('textarea').remove()")
            .await
            .expect("remove search");
        let unknown = manager
            .prompt_readiness("current")
            .await
            .expect("unknown auth");
        assert_eq!(unknown["ready"], false);
        assert_eq!(unknown["login_required"], false);
        // A localhost page would accept any ProseMirror. Exercise the provider
        // rules, including a near miss that differs by one form attribute.
        let thread = r#"<form data-thread-find-composer data-composer-placement="bottom">
            <div data-composer-body><div class="ProseMirror" data-composer-markdown
            role="textbox" contenteditable="true" style="height:36px"></div></div></form>"#;
        let cases = [
            (thread.to_owned(), true),
            (thread.replace("data-thread-find-composer", ""), false),
            (thread.replace("data-composer-body", ""), false),
            (
                thread
                    .replace("class=", "id=prompt-textarea class=")
                    .replace("<form ", "<form data-chatgpt-composer "),
                true,
            ),
            (format!("{thread}{thread}"), false),
            (
                format!("<textarea id=prompt-textarea></textarea>{thread}"),
                false,
            ),
            (format!("<aside>{thread}</aside>"), false),
            (format!("<div role=dialog>{thread}</div>"), false),
            (format!("<div role=search>{thread}</div>"), false),
            (format!("<div inert>{thread}</div>"), false),
            (format!("<div hidden>{thread}</div>"), false),
            (format!("<div aria-disabled=true>{thread}</div>"), false),
            (thread.replace("role=", "aria-readonly=true role="), false),
            (
                format!("<button data-testid=login-button>Login</button>{thread}"),
                false,
            ),
        ];
        for (html, ready) in cases {
            let result = page
                .evaluate(format!(
                    r#"(location => {{
                    document.querySelector('main').innerHTML = {};
                    const select = {SELECT_COMPOSER_SCRIPT};
                    const matched = !!select().selector;
                    return [matched, document.querySelectorAll('{COMPOSER_SELECTOR}').length];
                }})({{hostname:'chatgpt.com'}})"#,
                    json!(html)
                ))
                .await
                .expect("thread composer")
                .into_value::<Value>()
                .expect("result");
            assert_eq!(result, json!([ready, u8::from(ready)]), "{html}");
        }
        // Losing the editor after claiming it is different from checking an
        // empty page again. A replacement can have the very same attributes.
        let checks = page
            .evaluate(format!(
                r#"(location => {{
                document.querySelector('main').innerHTML = {};
                const select = {SELECT_COMPOSER_SCRIPT};
                const input = document.querySelector(select('claim').selector);
                const owned = select('verify');
                input.focus = function() {{
                    HTMLElement.prototype.focus.call(this);
                    this.textContent = 'human edit';
                }};
                const focused = ({FOCUS_AND_SELECT_SCRIPT})(
                    {{expected:'', url:location.href}}, select, {COMPOSER_ATTACHMENTS_SCRIPT});
                const changed = input.textContent;
                input.replaceWith(input.cloneNode(true));
                select();
                return [owned, focused, changed, select('verify')];
            }})({{hostname:'chatgpt.com',href:location.href}})"#,
                json!(thread)
            ))
            .await
            .expect("recheck editor")
            .into_value::<Value>()
            .expect("result");
        assert_eq!(checks, json!([true, false, "human edit", false]));
        manager.close("current").await.expect("close");
        server.abort();
    }

    #[tokio::test]
    async fn current_chatgpt_user_bubble_is_required_for_delivery_receipt() {
        if crate::system_browser_path().is_none() {
            return;
        }
        let Some(_chrome_guard) = crate::browser_surface::chrome_test_guard().await else {
            return;
        };
        let temp = tempfile::tempdir().expect("fixture");
        let (url, server) = super::super::browser_surface_tests::local_page(
            "<main><textarea id=prompt-textarea></textarea><div data-content-search-unit-key><h4 data-conversation-role=assistant>Assistant</h4><div id=answer></div></div></main>",
        ).await;
        let manager = BrowserSurfaces::default();
        manager
            .open(
                "current-receipt",
                &temp.path().join("profile"),
                &url,
                800,
                600,
            )
            .await
            .expect("open");
        let page = manager.page("current-receipt").await.expect("page");
        let prompt = "[cccc] Browser batch webdelivery:A:current events=e1 actor=A\nTask";
        page.evaluate(format!(
            "document.querySelector('#answer').textContent={}",
            json!(prompt)
        ))
        .await
        .expect("assistant quote");
        assert!(
            !inspect_submission(&page, prompt, &submission_needles(prompt))
                .await
                .expect("quote")
                .echo_found
        );
        page.evaluate(format!("(() => {{const bubble=document.createElement('div');bubble.setAttribute('data-user-message-bubble','');bubble.textContent={};document.querySelector('main').append(bubble)}})()", json!(prompt))).await.expect("user bubble");
        assert!(
            inspect_submission(&page, prompt, &submission_needles(prompt))
                .await
                .expect("receipt")
                .echo_found
        );
        manager.close("current-receipt").await.expect("close");
        server.abort();
    }

    #[tokio::test]
    async fn current_chatgpt_layout_submits_once_and_protects_drafts_and_generation() {
        if crate::system_browser_path().is_none() {
            return;
        }
        let Some(_chrome_guard) = crate::browser_surface::chrome_test_guard().await else {
            return;
        };
        let temp = tempfile::tempdir().expect("fixture");
        let (url, server) = super::super::browser_surface_tests::local_page(r#"
            <main><form data-chatgpt-composer><div data-composer-body>
            <div class=ProseMirror role=textbox data-composer-markdown contenteditable=true style="width:400px;height:40px"></div>
            <button type=button aria-label="Send prompt">Send</button></div></form></main>
            <script>window.sends=0;document.querySelector('button').onclick=()=>{
              window.sends++;const composer=document.querySelector('[contenteditable]');
              const bubble=document.createElement('div');bubble.setAttribute('data-user-message-bubble','');
              bubble.textContent=composer.innerText;document.querySelector('main').prepend(bubble);composer.textContent='';
            };</script>"#).await;
        let surfaces = BrowserSurfaces::default();
        surfaces
            .open("current-send", &temp.path().join("profile"), &url, 800, 600)
            .await
            .expect("open");
        let page = surfaces.page("current-send").await.expect("page");
        let prompt = "[cccc] Browser batch webdelivery:A:layout events=e1 actor=A\nTask";
        let result = surfaces
            .submit_delivery_prompt("current-send", &url, prompt, None)
            .await
            .expect("submit");
        assert!(matches!(result, PromptSubmissionOutcome::Verified(_)));
        page.evaluate("document.querySelector('[contenteditable]').textContent='keep human draft'")
            .await
            .expect("draft");
        let blocked = surfaces
            .submit_delivery_prompt("current-send", &url, "next task", None)
            .await
            .expect("blocked");
        assert!(matches!(blocked, PromptSubmissionOutcome::Ambiguous(_)));
        assert_eq!(
            page.evaluate("document.querySelector('[contenteditable]').textContent")
                .await
                .expect("draft survives")
                .into_value::<String>()
                .expect("text"),
            "keep human draft"
        );
        page.evaluate("document.querySelector('[contenteditable]').textContent='';document.querySelector('button').setAttribute('aria-label','Stop streaming');document.querySelector('button').textContent='Stop'").await.expect("generation");
        let blocked = surfaces
            .submit_delivery_prompt("current-send", &url, "next task", None)
            .await
            .expect("busy");
        assert!(matches!(blocked, PromptSubmissionOutcome::Deferred(_)));
        assert_eq!(
            page.evaluate("window.sends")
                .await
                .expect("sends")
                .into_value::<usize>()
                .expect("count"),
            1
        );
        surfaces.close("current-send").await.expect("close");
        server.abort();
    }

    #[tokio::test]
    async fn composer_attachment_keeps_the_draft_unsent() {
        if crate::system_browser_path().is_none() {
            return;
        }
        let Some(_chrome_guard) = crate::browser_surface::chrome_test_guard().await else {
            return;
        };
        let temp = tempfile::tempdir().expect("fixture");
        let manager = BrowserSurfaces::default();
        let prompt = "[cccc] Browser batch webdelivery:A:attached events=e1 actor=A\nTask";
        let state = "({sends:window.sends,draft:document.querySelector('textarea').value})";
        // A draft that already holds an attachment is left alone: no text is
        // written into it and nothing is sent.
        let (before_url, before_server) = super::super::browser_surface_tests::local_page(r#"<main><form><div data-testid="attachment">report.pdf</div><textarea id="prompt-textarea"></textarea><button id="composer-submit-button" type="submit">Send</button></form></main><script>
            window.sends=0;
            document.querySelector('button').onclick=e=>{e.preventDefault();e.stopPropagation();window.sends++;};
        </script>"#).await;
        manager
            .open(
                "attached",
                &temp.path().join("profile-a"),
                &before_url,
                800,
                600,
            )
            .await
            .expect("open");
        let result = manager
            .submit_delivery_prompt("attached", &before_url, prompt, None)
            .await
            .expect("submit");
        let PromptSubmissionOutcome::Ambiguous(evidence) = result else {
            panic!("a draft holding an attachment must stay untouched")
        };
        assert_eq!(evidence["submission_evidence"], "composer_occupied");
        let page = manager.page("attached").await.expect("page");
        assert_eq!(
            page.evaluate(state)
                .await
                .expect("state")
                .into_value::<Value>()
                .expect("json"),
            json!({"sends":0,"draft":""})
        );
        manager.close("attached").await.expect("close");
        before_server.abort();

        // An attachment added once the batch is staged stops the send too.
        let (after_url, after_server) = super::super::browser_surface_tests::local_page(r#"<main><form><textarea id="prompt-textarea"></textarea><button id="composer-submit-button" type="submit">Send</button></form></main><script>
            window.sends=0;
            const form=document.querySelector('form');
            document.querySelector('textarea').addEventListener('input',()=>{
                if (form.querySelector('[data-testid="attachment"]')) return;
                const file=document.createElement('div');file.dataset.testid='attachment';file.textContent='report.pdf';form.prepend(file);
            });
            document.querySelector('button').onclick=e=>{e.preventDefault();e.stopPropagation();window.sends++;};
        </script>"#).await;
        manager
            .open("late", &temp.path().join("profile-b"), &after_url, 800, 600)
            .await
            .expect("open");
        let result = manager
            .submit_delivery_prompt("late", &after_url, prompt, None)
            .await
            .expect("submit");
        let PromptSubmissionOutcome::Deferred(evidence) = result else {
            panic!("an attachment added before Send must keep the batch unsent")
        };
        assert_eq!(evidence["submission_evidence"], "staged_draft_changed");
        let page = manager.page("late").await.expect("page");
        assert_eq!(
            page.evaluate(state)
                .await
                .expect("state")
                .into_value::<Value>()
                .expect("json"),
            json!({"sends":0,"draft":prompt})
        );
        manager.close("late").await.expect("close");
        after_server.abort();
    }

    #[tokio::test]
    async fn send_activation_rechecks_ownership_and_uses_the_button_handler_once() {
        if crate::system_browser_path().is_none() {
            return;
        }
        let Some(_chrome_guard) = crate::browser_surface::chrome_test_guard().await else {
            return;
        };
        let temp = tempfile::tempdir().expect("fixture");
        let manager = BrowserSurfaces::default();
        let (url, server) = super::super::browser_surface_tests::local_page("<main></main>").await;
        manager
            .open("activation", &temp.path().join("profile"), &url, 800, 600)
            .await
            .expect("open");
        let page = manager.page("activation").await.expect("page");
        let observed_url = page.url().await.expect("URL").expect("loaded URL");
        let prompt = "[cccc] Browser batch webdelivery:A:activation events=e1 actor=A\nTask";
        let needles = submission_needles(prompt);
        for case in [
            "edited",
            "disabled",
            "aria_disabled",
            "covered",
            "running",
            "manual",
            "navigated",
            "replaced",
            "ready",
        ] {
            page.evaluate(format!(r#"(() => {{
                history.replaceState(null,'',{});
                document.body.innerHTML='<main><form><textarea id="prompt-textarea"></textarea><button id="composer-submit-button" type="submit" style="position:absolute;left:20px;top:200px;width:80px;height:30px">Send</button></form></main>';
                const input=document.querySelector('textarea'); input.value={};
                window.sends=0; window.formSubmits=0; window.pointerDowns=0;
                document.querySelector('button').onpointerdown=()=>window.pointerDowns++;
                document.querySelector('form').onsubmit=e=>{{e.preventDefault();window.formSubmits++}};
                document.querySelector('button').onclick=e=>{{
                    e.preventDefault(); e.stopPropagation(); window.sends++;
                    const a=document.createElement('article'); a.dataset.messageAuthorRole='user';
                    a.textContent=input.value; document.querySelector('main').prepend(a); input.value='';
                }};
            }})()"#, json!(url), json!(prompt))).await.expect("fixture");
            wait_for_composer(&page).await.expect("composer");
            let candidate = inspect_send_control(&page).await.expect("ready control");
            assert!(!candidate.selector.is_empty());
            let mutation = match case {
                "edited" => "document.querySelector('textarea').value='Human draft'",
                "disabled" => "document.querySelector('button').disabled=true",
                "aria_disabled" => {
                    "document.querySelector('button').setAttribute('aria-disabled','true')"
                }
                "covered" => {
                    "document.body.insertAdjacentHTML('beforeend','<div style=\"position:absolute;left:20px;top:200px;width:80px;height:30px;background:white\"></div>')"
                }
                "running" => {
                    "document.body.insertAdjacentHTML('beforeend','<button aria-label=Stop>Stop</button>')"
                }
                "manual" => {
                    "const a=document.createElement('article');a.dataset.messageAuthorRole='user';a.textContent=document.querySelector('textarea').value;document.querySelector('main').prepend(a)"
                }
                "navigated" => "history.replaceState(null,'','/another-conversation')",
                "replaced" => "document.querySelector('button').id='another-control'",
                _ => "void 0",
            };
            page.evaluate(mutation).await.expect("intervening change");
            let activation =
                activate_send_control(&page, Some(&candidate), prompt, &needles, &observed_url)
                    .await
                    .expect("activation");
            assert_eq!(activation.invoked, case == "ready", "{case}");
            assert_eq!(activation.unsafe_state, case != "ready", "{case}");
            assert!(activation.error.is_empty());
            let actual = page.evaluate("({sends:window.sends,formSubmits:window.formSubmits,pointerDowns:window.pointerDowns,draft:document.querySelector('textarea').value})").await.expect("result").into_value::<Value>().expect("json");
            assert_eq!(actual["sends"], u32::from(case == "ready"), "{case}");
            assert_eq!(actual["formSubmits"], 0, "do not bypass the button handler");
            assert_eq!(actual["pointerDowns"], 0, "no native pointer dispatch");
            assert_eq!(
                actual["draft"],
                match case {
                    "ready" => "",
                    "edited" => "Human draft",
                    _ => prompt,
                },
                "{case}"
            );
            if case == "ready" {
                assert_eq!(activation.action, "#composer-submit-button:dom_click");
                let repeated =
                    activate_send_control(&page, Some(&candidate), prompt, &needles, &observed_url)
                        .await
                        .expect("receipt check");
                assert!(
                    !repeated.invoked,
                    "an existing receipt prevents resubmission"
                );
            }
        }
        manager.close("activation").await.expect("close");
        server.abort();
    }

    #[tokio::test]
    async fn submission_receipt_requires_the_current_batch_in_a_user_message() {
        if crate::system_browser_path().is_none() {
            return;
        }
        let Some(_chrome_guard) = crate::browser_surface::chrome_test_guard().await else {
            return;
        };
        let temp = tempfile::tempdir().expect("fixture");
        let manager = BrowserSurfaces::default();
        let (url, server) = super::super::browser_surface_tests::local_page(
            "<main><textarea id='prompt-textarea'></textarea></main>",
        )
        .await;
        manager
            .open("receipt", &temp.path().join("profile"), &url, 800, 600)
            .await
            .expect("open");
        let page = manager.page("receipt").await.expect("page");
        let prompt =
            "[cccc] Browser batch webdelivery:A:current events=e1,e2 actor=A\nDo the task.";
        let _ = wait_for_composer(&page).await.expect("composer");
        for (role, text) in [
            ("assistant", prompt),
            (
                "user",
                "[cccc] Browser batch webdelivery:A:old events=e1,e2 actor=A",
            ),
            (
                "user",
                "[cccc] Browser batch webdelivery:A:current events=e1,e2 actor=B",
            ),
            (
                "user",
                "[cccc] Browser batch webdelivery:A:current events=e1,e2 actor=AB",
            ),
        ] {
            page.evaluate(format!("(() => {{const a=document.createElement('article');a.dataset.messageAuthorRole={};a.dataset.testid='conversation-turn-1';a.textContent={};document.querySelector('main').append(a);}})()",json!(role),json!(text))).await.expect("non-receipt");
            let snapshot = inspect_submission(&page, prompt, &submission_needles(prompt))
                .await
                .expect("inspect");
            assert!(!snapshot.echo_found, "{role}: {text}");
        }
        page.evaluate(format!("(() => {{const a=document.createElement('article');a.dataset.messageAuthorRole='user';a.textContent={};document.querySelector('main').append(a);}})()",json!(prompt))).await.expect("actual receipt");
        assert!(
            inspect_submission(&page, prompt, &submission_needles(prompt))
                .await
                .expect("inspect receipt")
                .echo_found
        );
        manager.close("receipt").await.expect("close");
        server.abort();
    }

    #[tokio::test]
    async fn send_wait_preserves_covered_controls_and_changed_drafts() {
        if crate::system_browser_path().is_none() {
            return;
        }
        let Some(_chrome_guard) = crate::browser_surface::chrome_test_guard().await else {
            return;
        };
        let temp = tempfile::tempdir().expect("fixture");
        let manager = BrowserSurfaces::default();
        let (url, server) = super::super::browser_surface_tests::local_page(r#"<main><form onsubmit="event.preventDefault();window.sends++"><textarea id="prompt-textarea"></textarea><button id="composer-submit-button" type="submit" style="position:absolute;left:20px;top:200px;width:80px;height:30px">Send</button></form><div id="cover" style="position:absolute;left:20px;top:200px;width:80px;height:30px;background:white" onclick="window.wrongClicks++"></div></main><script>window.sends=0;window.wrongClicks=0;</script>"#).await;
        manager
            .open("protected", &temp.path().join("profile"), &url, 800, 600)
            .await
            .expect("open");
        let page = manager.page("protected").await.expect("page");
        let result = manager
            .submit_delivery_prompt("protected", &url, "Pending batch", None)
            .await
            .expect("covered send");
        assert!(
            matches!(result, PromptSubmissionOutcome::Deferred(_)),
            "a covered button cannot fall through to form or keyboard submission"
        );
        assert_eq!(page.evaluate("({sends:window.sends, wrong:window.wrongClicks,draft:document.querySelector('textarea').value})").await.expect("snapshot").into_value::<Value>().expect("json"),json!({"sends":0,"wrong":0,"draft":"Pending batch"}));
        page.evaluate("document.querySelector('#cover').remove();const t=document.querySelector('textarea');t.value='';t.oninput=()=>{const b=document.querySelector('button');b.disabled=true;setTimeout(()=>{t.value='Human draft edited during send readiness';b.disabled=false},100)}").await.expect("edit during wait");
        let result = manager
            .submit_delivery_prompt("protected", &url, "Next batch", None)
            .await
            .expect("changed draft");
        assert!(matches!(result, PromptSubmissionOutcome::Ambiguous(_)));
        assert_eq!(
            page.evaluate("({sends:window.sends,draft:document.querySelector('textarea').value})")
                .await
                .expect("preserved draft")
                .into_value::<Value>()
                .expect("json"),
            json!({"sends":0,"draft":"Human draft edited during send readiness"})
        );
        // A manual send may appear before React clears the composer. Receipt
        // ownership, not the remaining draft, must prevent a second click.
        page.evaluate("(() => {const t=document.querySelector('textarea');t.value='';t.oninput=()=>{const b=document.querySelector('button');b.disabled=true;setTimeout(()=>{const a=document.createElement('article');a.dataset.messageAuthorRole='user';a.textContent=t.value;document.querySelector('main').append(a);b.disabled=false},100)};})()").await.expect("manual receipt during wait");
        let result = manager
            .submit_delivery_prompt("protected", &url, "Manually sent batch", None)
            .await
            .expect("manual receipt");
        assert!(matches!(result, PromptSubmissionOutcome::Verified(_)));
        assert_eq!(
            page.evaluate("window.sends")
                .await
                .expect("no duplicate send")
                .into_value::<u32>()
                .expect("count"),
            0
        );
        manager.close("protected").await.expect("close");
        server.abort();
    }

    #[tokio::test]
    async fn owned_draft_recovery_rechecks_composer_and_page_before_replacement() {
        if crate::system_browser_path().is_none() {
            return;
        }
        let Some(_chrome_guard) = crate::browser_surface::chrome_test_guard().await else {
            return;
        };
        let temp = tempfile::tempdir().expect("fixture");
        let manager = BrowserSurfaces::default();
        let (url, server) = super::super::browser_surface_tests::local_page("<main></main>").await;
        manager
            .open("owned", &temp.path().join("profile"), &url, 800, 600)
            .await
            .expect("browser");
        let page = manager.page("owned").await.expect("page");
        let old = "[user -> browser-test] Verified old draft.";
        let prompt = "[CCCC] Rebuilt bootstrap and recovered delivery batch.";
        for editable in [false, true] {
            for case in [
                "unchanged",
                "edited",
                "cleared",
                "history",
                "generating",
                "navigated",
            ] {
                let element = if editable {
                    "<div id='prompt-textarea' contenteditable='true' role='textbox' style='width:400px;height:100px'></div>"
                } else {
                    "<textarea id='prompt-textarea' style='width:400px;height:100px'></textarea>"
                };
                let html = format!(
                    "<main><form>{element}<button type='submit'>Send</button></form></main>"
                );
                page.evaluate(format!(r#"(() => {{
                    history.replaceState(null,'',{});
                    document.body.innerHTML={};
                    window.sends=0;
                    window.readDraft=()=>{{ const n=document.querySelector('#prompt-textarea'); return 'value' in n?n.value:n.textContent; }};
                    window.writeDraft=(text)=>{{ const n=document.querySelector('#prompt-textarea'); if('value' in n)n.value=text;else n.textContent=text; }};
                    window.writeDraft({});
                    document.querySelector('form').onsubmit=(e)=>{{e.preventDefault(); window.sends++; const a=document.createElement('article'); a.dataset.messageAuthorRole='user'; a.textContent=window.readDraft(); document.querySelector('main').append(a); window.writeDraft('');}};
                }})()"#, serde_json::to_string(&url).expect("url"),serde_json::to_string(&html).expect("html"),serde_json::to_string(old).expect("old"))).await.expect("reset fixture");
                assert_eq!(
                    manager
                        .inspect_staged_prompt("owned", &url, old)
                        .await
                        .expect("precheck")["recoverable"],
                    true
                );
                let mutation = match case {
                    "edited" => "window.writeDraft('A newer human draft')",
                    "cleared" => "window.writeDraft('')",
                    "history" => {
                        "document.querySelector('main').insertAdjacentHTML('beforeend', '<article data-message-author-role=user>A message already sent</article>')"
                    }
                    "generating" => {
                        "document.querySelector('main').insertAdjacentHTML('beforeend', '<button aria-label=Stop>Stop</button>')"
                    }
                    "navigated" => "history.replaceState(null,'','/another-page')",
                    _ => "void 0",
                };
                page.evaluate(mutation)
                    .await
                    .expect("change after early inspection");
                let before: String = page
                    .evaluate("window.readDraft()")
                    .await
                    .expect("before")
                    .into_value()
                    .expect("text");
                let page_before = page.url().await.expect("url");
                let outcome = manager
                    .submit_delivery_prompt("owned", &url, prompt, Some(old))
                    .await
                    .expect("recovery");
                let sends: usize = page
                    .evaluate("window.sends")
                    .await
                    .expect("sends")
                    .into_value()
                    .expect("count");
                if case == "unchanged" {
                    assert!(
                        matches!(outcome, PromptSubmissionOutcome::Verified(_)),
                        "owned draft must recover"
                    );
                    assert_eq!(sends, 1);
                } else {
                    let PromptSubmissionOutcome::Ambiguous(evidence) = outcome else {
                        panic!("changed recovery must stop: {case}")
                    };
                    assert_eq!(
                        evidence["submission_evidence"], "staged_draft_changed",
                        "{case}"
                    );
                    assert_eq!(sends, 0, "{case}");
                    assert_eq!(
                        page.evaluate("window.readDraft()")
                            .await
                            .expect("after")
                            .into_value::<String>()
                            .expect("text"),
                        before,
                        "preserve {case}"
                    );
                    assert_eq!(
                        page.url().await.expect("url"),
                        page_before,
                        "do not navigate on {case}"
                    );
                }
            }
        }
        manager.close("owned").await.expect("close");
        server.abort();
    }

    #[tokio::test]
    async fn unverified_submission_and_user_drafts_are_never_overwritten() {
        if crate::system_browser_path().is_none() {
            return;
        }
        let Some(_chrome_guard) = crate::browser_surface::chrome_test_guard().await else {
            return;
        };
        let temp = tempfile::tempdir().expect("fixture");
        let manager = BrowserSurfaces::default();
        let (url, server) = super::super::browser_surface_tests::local_page(
            "<main><article data-message-author-role='user'>Existing message</article><form onsubmit='event.preventDefault(); window.clicks=(window.clicks||0)+1'><textarea id='prompt-textarea'></textarea><button type='submit'>Send</button></form></main>"
        ).await;
        manager
            .open("draft", &temp.path().join("profile"), &url, 800, 600)
            .await
            .expect("open");
        let page = manager.page("draft").await.expect("page");
        let first = manager
            .submit_delivery_prompt("draft", &url, "original unsent batch", None)
            .await
            .expect("attempt");
        assert!(matches!(first, PromptSubmissionOutcome::Ambiguous(_)));
        for (element, original) in [
            ("textarea", "original unsent batch"),
            ("contenteditable", "human draft"),
        ] {
            if element == "contenteditable" {
                page.evaluate("document.querySelector('textarea').outerHTML = '<div id=prompt-textarea contenteditable=true role=textbox style=width:400px;height:60px>human draft</div>'").await.expect("editable draft");
            }
            let next = manager
                .submit_delivery_prompt("draft", &url, "later incoming batch", None)
                .await
                .expect("blocked");
            let PromptSubmissionOutcome::Ambiguous(evidence) = next else {
                panic!("must block occupied composer")
            };
            assert_eq!(evidence["submission_evidence"], "composer_occupied");
            let snapshot = inspect_submission(&page, original, &[])
                .await
                .expect("preserved");
            assert!(snapshot.composer_exact);
            assert_eq!(
                page.evaluate("window.clicks")
                    .await
                    .expect("clicks")
                    .into_value::<usize>()
                    .expect("number"),
                1
            );
        }
        page.evaluate("document.querySelector('#prompt-textarea').textContent=''; document.querySelector('form').onsubmit=(e)=>{e.preventDefault(); const input=document.querySelector('#prompt-textarea'); const msg=document.createElement('article'); msg.dataset.messageAuthorRole='user'; msg.textContent=input.textContent; document.querySelector('main').append(msg); input.textContent='';}").await.expect("manual clear");
        let next = manager
            .submit_delivery_prompt("draft", &url, "confirmed new batch", None)
            .await
            .expect("submit");
        assert!(matches!(next, PromptSubmissionOutcome::Verified(_)));
        manager.close("draft").await.expect("close");
        server.abort();
    }

    #[tokio::test]
    async fn chatgpt_auth_and_landing_inputs_are_not_conversation_composers() {
        if crate::system_browser_path().is_none() {
            return;
        }
        let Some(_chrome_guard) = crate::browser_surface::chrome_test_guard().await else {
            return;
        };
        let temp = tempfile::tempdir().expect("tempdir");
        let manager = BrowserSurfaces::default();
        let (url, server) = super::super::browser_surface_tests::local_page("<main></main>").await;
        manager
            .open("composer", &temp.path().join("profile"), &url, 800, 600)
            .await
            .expect("open");
        let page = manager.page("composer").await.expect("page");
        page.evaluate("document.body.innerHTML = '<input name=username><textarea placeholder=Ask></textarea>'").await.expect("landing page");
        for host in ["chatgpt.com", "auth.openai.com"] {
            // Exercise the production selector against an offline DOM, supplying
            // only the hostname instead of contacting the provider in this test.
            let script =
                format!("(location => ({SELECT_COMPOSER_SCRIPT})())({{hostname:{host:?}}})");
            let candidate = page
                .evaluate(script)
                .await
                .expect("inspect inputs")
                .into_value::<ComposerCandidate>()
                .expect("candidate");
            assert!(
                candidate.selector.is_empty(),
                "{host} input is not a composer"
            );
        }
        page.evaluate("document.querySelector('textarea').id = 'prompt-textarea'")
            .await
            .expect("conversation");
        let candidate = page
            .evaluate(format!(
                "(location => ({SELECT_COMPOSER_SCRIPT})())({{hostname:'chatgpt.com'}})"
            ))
            .await
            .expect("composer")
            .into_value::<ComposerCandidate>()
            .expect("candidate");
        assert!(!candidate.selector.is_empty());
        manager.close("composer").await.expect("close");
        server.abort();
    }
}
