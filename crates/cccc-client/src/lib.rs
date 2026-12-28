#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
use cccc_contracts::{DaemonAddress, DaemonRequest, DaemonResponse};
use cccc_core::HomeLayout;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use thiserror::Error;
use tokio::sync::RwLock;

pub mod attended_update;
mod connection;
pub mod owned_mcp;
pub mod session_node;
use connection::Connection;
pub use connection::DaemonStream;

/// The address file the running daemon writes for its clients.
#[must_use]
pub fn address_path(home: &HomeLayout) -> PathBuf {
    home.daemon_dir().join("ccccd.addr.json")
}

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("daemon address unavailable at {0}")]
    AddressUnavailable(PathBuf),
    #[error("invalid daemon address: {0}")]
    InvalidAddress(String),
    #[error("daemon transport failed: {0}")]
    Transport(#[from] std::io::Error),
    #[error("daemon protocol failed: {0}")]
    Protocol(#[from] serde_json::Error),
    #[error("CCCC could not be reached in time. This request was not sent. Retry only this step.")]
    Timeout,
    #[error("daemon request outcome is unknown for {op}: {message}")]
    OutcomeUnknown { op: String, message: String },
}

#[derive(Debug, Clone)]
pub struct DaemonClient {
    home: HomeLayout,
    timeout: Duration,
    connect_wait: Duration,
    shared: Arc<ClientShared>,
    use_voice_origin: bool,
}

#[derive(Debug, Default)]
struct ClientShared {
    address: RwLock<Option<DaemonAddress>>,
}

#[derive(Debug)]
enum CallFailure {
    Connect(ClientError),
    Exchange(ClientError),
}

impl CallFailure {
    fn into_client_error(self) -> ClientError {
        match self {
            Self::Connect(error) | Self::Exchange(error) => error,
        }
    }
}

impl DaemonClient {
    #[must_use]
    pub fn new(home: HomeLayout) -> Self {
        Self {
            home,
            timeout: Duration::from_secs(60),
            connect_wait: Duration::ZERO,
            shared: Arc::new(ClientShared::default()),
            use_voice_origin: true,
        }
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Wait for a daemon that is temporarily absent, only before a request
    /// can be sent. This does not start a daemon or replay an exchange. The
    /// ordinary request timeout still bounds the entire call, including wait.
    /// Stream upgrades retain their existing connection behavior.
    #[must_use]
    pub fn with_connect_wait(mut self, budget: Duration) -> Self {
        self.connect_wait = budget;
        self
    }

    /// Host services do not inherit an assistant subprocess's identity.
    #[must_use]
    pub fn without_voice_origin(mut self) -> Self {
        self.use_voice_origin = false;
        self
    }

    fn apply_voice_origin(&self, request: &mut DaemonRequest, origin: Option<String>) {
        use cccc_contracts::group_terminal::{CHET_INSTANCE_ARG, CHET_INSTANCE_ENV};
        if !self.use_voice_origin {
            request
                .args
                .remove(cccc_core::voice_notifications::ORIGIN_ARG);
            request.args.remove(CHET_INSTANCE_ARG);
            return;
        }
        if request.op == "group_terminal_agent" {
            request
                .args
                .remove(cccc_core::voice_notifications::ORIGIN_ARG);
        }
        if matches!(
            request.op.as_str(),
            "send"
                | "message_send"
                | "send_files"
                | "reply"
                | "tracked_send"
                | "send_cross_group"
                | "connect_send"
                | "connect_send_files"
                | "message_upload_preflight"
                | "context_sync"
                | "group_terminal_agent"
        ) && let Some(origin) = origin.filter(|value| !value.is_empty())
        {
            request.args.insert(
                cccc_core::voice_notifications::ORIGIN_ARG.into(),
                serde_json::Value::String(origin),
            );
        }
        if request.op == "group_terminal_agent" {
            request.args.remove(CHET_INSTANCE_ARG);
            if let Some(instance) = cccc_core::home::terminal_instance(CHET_INSTANCE_ENV)
                && !instance.is_empty()
            {
                request.args.insert(
                    CHET_INSTANCE_ARG.into(),
                    serde_json::Value::String(instance),
                );
            }
        }
    }

    pub async fn call(&self, request: &DaemonRequest) -> Result<DaemonResponse, ClientError> {
        let mut request = request.clone();
        let origin = self
            .use_voice_origin
            .then(|| std::env::var(cccc_core::voice_notifications::ORIGIN_ENV).ok())
            .flatten();
        self.apply_voice_origin(&mut request, origin);
        let exchange_started = AtomicBool::new(false);
        match tokio::time::timeout(self.timeout, self.call_inner(&request, &exchange_started)).await
        {
            Ok(result) => result,
            Err(_) if exchange_started.load(Ordering::Acquire) => {
                Err(ClientError::OutcomeUnknown {
                    op: request.op.clone(),
                    message: "request timed out after exchange started".into(),
                })
            }
            Err(_) => Err(ClientError::Timeout),
        }
    }

    /// Opens a dedicated connection and preserves it after the response line
    /// for protocol operations that upgrade to a raw stream.
    pub async fn upgrade(
        &self,
        request: &DaemonRequest,
    ) -> Result<(DaemonResponse, DaemonStream), ClientError> {
        let exchange_started = AtomicBool::new(false);
        match tokio::time::timeout(self.timeout, self.upgrade_inner(request, &exchange_started))
            .await
        {
            Ok(result) => result,
            Err(_) if exchange_started.load(Ordering::Acquire) => {
                Err(ClientError::OutcomeUnknown {
                    op: request.op.clone(),
                    message: "request timed out after exchange started".into(),
                })
            }
            Err(_) => Err(ClientError::Timeout),
        }
    }

    async fn call_inner(
        &self,
        request: &DaemonRequest,
        exchange_started: &AtomicBool,
    ) -> Result<DaemonResponse, ClientError> {
        match self.call_once(request, exchange_started).await {
            Err(CallFailure::Connect(ClientError::Transport(_))) => {
                self.invalidate_transport().await;
                match self.call_once(request, exchange_started).await {
                    Err(CallFailure::Exchange(error)) => {
                        self.invalidate_transport().await;
                        Err(outcome_unknown(request, error))
                    }
                    Err(error) => Err(error.into_client_error()),
                    Ok(response) => Ok(response),
                }
            }
            Err(CallFailure::Exchange(error)) => {
                self.invalidate_transport().await;
                Err(outcome_unknown(request, error))
            }
            Err(error) => Err(error.into_client_error()),
            Ok(response) => Ok(response),
        }
    }

    async fn upgrade_inner(
        &self,
        request: &DaemonRequest,
        exchange_started: &AtomicBool,
    ) -> Result<(DaemonResponse, DaemonStream), ClientError> {
        match self.upgrade_once(request, exchange_started).await {
            Err(CallFailure::Connect(ClientError::Transport(_))) => {
                self.invalidate_transport().await;
                match self.upgrade_once(request, exchange_started).await {
                    Err(CallFailure::Exchange(error)) => {
                        self.invalidate_transport().await;
                        Err(outcome_unknown(request, error))
                    }
                    Err(error) => Err(error.into_client_error()),
                    Ok(result) => Ok(result),
                }
            }
            Err(CallFailure::Exchange(error)) => {
                self.invalidate_transport().await;
                Err(outcome_unknown(request, error))
            }
            Err(error) => Err(error.into_client_error()),
            Ok(result) => Ok(result),
        }
    }

    async fn upgrade_once(
        &self,
        request: &DaemonRequest,
        exchange_started: &AtomicBool,
    ) -> Result<(DaemonResponse, DaemonStream), CallFailure> {
        let mut connection = self.connect().await.map_err(CallFailure::Connect)?;
        exchange_started.store(true, Ordering::Release);
        let response = connection
            .exchange(request)
            .await
            .map_err(CallFailure::Exchange)?;
        Ok((response, DaemonStream::new(connection)))
    }

    async fn call_once(
        &self,
        request: &DaemonRequest,
        exchange_started: &AtomicBool,
    ) -> Result<DaemonResponse, CallFailure> {
        let mut connection = self
            .connect_for_call()
            .await
            .map_err(CallFailure::Connect)?;
        exchange_started.store(true, Ordering::Release);
        connection
            .exchange(request)
            .await
            .map_err(CallFailure::Exchange)
    }

    async fn connect(&self) -> Result<Connection, ClientError> {
        let address = self.address().await?;
        Connection::connect(&address).await
    }

    async fn connect_for_call(&self) -> Result<Connection, ClientError> {
        if self.connect_wait.is_zero() {
            return self.connect().await;
        }
        let deadline = tokio::time::Instant::now() + self.connect_wait.min(self.timeout);
        loop {
            match tokio::time::timeout_at(deadline, self.connect()).await {
                Ok(Ok(connection)) => return Ok(connection),
                Ok(Err(error)) if retryable_connect(&error) => {
                    self.invalidate_transport().await;
                    if tokio::time::Instant::now() >= deadline {
                        return Err(ClientError::Timeout);
                    }
                    tokio::time::sleep_until(
                        deadline.min(tokio::time::Instant::now() + Duration::from_millis(100)),
                    )
                    .await;
                }
                Ok(Err(error)) => return Err(error),
                Err(_) => return Err(ClientError::Timeout),
            }
        }
    }

    async fn address(&self) -> Result<DaemonAddress, ClientError> {
        if let Some(address) = self.shared.address.read().await.clone() {
            return Ok(address);
        }
        let path = address_path(&self.home);
        let raw = tokio::fs::read(&path).await.map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ClientError::AddressUnavailable(path)
            } else {
                ClientError::Transport(error)
            }
        })?;
        let address: DaemonAddress = serde_json::from_slice(&raw)?;
        *self.shared.address.write().await = Some(address.clone());
        Ok(address)
    }

    async fn invalidate_transport(&self) {
        *self.shared.address.write().await = None;
    }
}

fn retryable_connect(error: &ClientError) -> bool {
    match error {
        ClientError::AddressUnavailable(_) => true,
        ClientError::Transport(error) => matches!(
            error.kind(),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
        ),
        _ => false,
    }
}

fn outcome_unknown(request: &DaemonRequest, error: ClientError) -> ClientError {
    match error {
        ClientError::Transport(error) => ClientError::OutcomeUnknown {
            op: request.op.clone(),
            message: error.to_string(),
        },
        ClientError::Protocol(error) => ClientError::OutcomeUnknown {
            op: request.op.clone(),
            message: error.to_string(),
        },
        other => other,
    }
}

#[cfg(test)]
mod tests;
