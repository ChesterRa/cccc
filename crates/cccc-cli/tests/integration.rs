#[path = "suite/daemon_self_launch.rs"]
mod daemon_self_launch;

#[path = "suite/kimi_setup.rs"]
mod kimi_setup;

#[cfg(unix)]
#[path = "suite/grok_setup.rs"]
mod grok_setup;

// Uses a /bin/sh stand-in for agy.
#[cfg(unix)]
#[path = "suite/antigravity_setup.rs"]
mod antigravity_setup;

// Uses /bin/sh stand-ins for the members' CLIs.
#[cfg(unix)]
#[path = "suite/group_start.rs"]
mod group_start;
