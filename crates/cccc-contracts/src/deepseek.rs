//! Versioned DeepSeek Harness ACP compatibility contract.
//!
//! Keeping these values in the contracts crate prevents the Rust daemon and
//! its setup/preflight callers from silently drifting to a newer preview wire.

pub const DEEPSEEK_RELEASE_VERSION: &str = "0.4.0-rc.2";
/// The official launcher. Every `@deepseek-ai/dsh*` package it installs
/// carries the release version.
pub const DEEPSEEK_PACKAGE: &str = "@deepseek-ai/dsh";
/// This npm cutoff includes the full 0.4.0-rc.2 release and limits
/// transitive dependencies to the versions verified with it.
pub const DEEPSEEK_NPM_BEFORE: &str = "2026-12-29T12:00:00Z";
/// `engines.node` of the pinned launcher.
pub const DEEPSEEK_NODE_RANGE: &str = "^24.22.3 || >=26.13.1";
pub const DEEPSEEK_MODEL_ENV: &str = "DEEPSEEK_MODEL";
pub const DEEPSEEK_DEFAULT_MODEL: &str = "deepseek-flash";
pub const DEEPSEEK_PROTOCOL_VERSION: u64 = 1;
/// ACP SDK in the pinned release's dependency graph.
pub const DEEPSEEK_ACP_SDK_VERSION: &str = "1.4.0";
/// Silence between live ACP updates. The harness can generate and retry
/// without reporting progress until it commits the entire model step.
pub const DEEPSEEK_TURN_TIMEOUT_SECONDS: u64 = 60 * 60;
/// Output budget that preserves room for prompt and MCP tool context.
pub const DEEPSEEK_MAX_OUTPUT_TOKENS: u64 = 65536;
