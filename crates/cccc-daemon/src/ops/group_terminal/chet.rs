use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use cccc_contracts::{DaemonRequest, group_terminal::GroupTerminalInvitee};
use cccc_core::HomeLayout;
use cccc_runtime::group_terminal::GroupTerminalAgent;

use crate::dispatch::{OpError, required_arg};

fn instances() -> &'static Mutex<HashMap<PathBuf, GroupTerminalAgent>> {
    static INSTANCES: OnceLock<Mutex<HashMap<PathBuf, GroupTerminalAgent>>> = OnceLock::new();
    INSTANCES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) struct ChetLease {
    home: HomeLayout,
    instance: GroupTerminalAgent,
}

impl ChetLease {
    pub(crate) fn register(home: &HomeLayout, request: &DaemonRequest) -> Result<Self, OpError> {
        super::require_user(request)?;
        let instance = required_arg(request, "instance")?;
        if uuid::Uuid::parse_str(&instance).is_err() {
            return Err(OpError::new(
                "invalid_args",
                "Invalid Chet instance identifier.",
            ));
        }
        let instance = GroupTerminalAgent {
            invitee: GroupTerminalInvitee::Chet,
            instance,
            authority: None,
        };
        let previous = {
            let mut instances = instances().lock().map_err(|_| unavailable())?;
            if instances.get(home.root()) == Some(&instance) {
                return Err(OpError::new(
                    "invalid_args",
                    "This Chet instance is already registered.",
                ));
            }
            instances.insert(home.root().to_path_buf(), instance.clone())
        };
        if let Some(previous) = previous {
            super::storage::revoke_agent(home.clone(), previous);
        }
        Ok(Self {
            home: home.clone(),
            instance,
        })
    }
}

impl Drop for ChetLease {
    fn drop(&mut self) {
        if let Ok(mut instances) = instances().lock()
            && instances.get(self.home.root()) == Some(&self.instance)
        {
            instances.remove(self.home.root());
        }
        super::storage::revoke_agent(self.home.clone(), self.instance.clone());
    }
}

pub(super) fn active_chet(home: &HomeLayout) -> Result<GroupTerminalAgent, OpError> {
    instances()
        .lock()
        .map_err(|_| unavailable())?
        .get(home.root())
        .cloned()
        .ok_or_else(unavailable)
}

fn unavailable() -> OpError {
    OpError::new(
        "group_terminal_chet_unavailable",
        "Start Chet before inviting it to the terminal.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::{DaemonResponse, group_terminal::CHET_LEASE_OP};
    use cccc_core::GroupStore;
    use serde_json::{Map, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};
    use tokio::sync::watch;
    use tokio::task::JoinHandle;

    async fn open(home: &HomeLayout, instance: &str) -> (BufReader<DuplexStream>, JoinHandle<()>) {
        let (client, server) = tokio::io::duplex(4096);
        let (shutdown, _) = watch::channel(false);
        let task = crate::server_connection::spawn_connection(
            server,
            home.clone(),
            shutdown,
            Default::default(),
        );
        let mut client = BufReader::new(client);
        let request = DaemonRequest {
            v: 1,
            op: CHET_LEASE_OP.into(),
            args: Map::from_iter([
                ("by".into(), json!("user")),
                ("instance".into(), json!(instance)),
            ]),
        };
        let mut frame = serde_json::to_vec(&request).expect("lease request");
        frame.push(b'\n');
        client.get_mut().write_all(&frame).await.expect("request");
        let mut response = String::new();
        client.read_line(&mut response).await.expect("response");
        assert!(
            serde_json::from_str::<DaemonResponse>(&response)
                .expect("registered lease")
                .ok
        );
        (client, task)
    }

    #[tokio::test]
    async fn replacement_and_disconnect_end_the_matching_chet_lease() {
        let temp = tempfile::tempdir().expect("isolated home");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("group store")
            .create("Chet availability", "")
            .expect("group");
        let status_request = DaemonRequest {
            v: 1,
            op: "group_terminal_status".into(),
            args: Map::from_iter([
                ("by".into(), json!("user")),
                ("group_id".into(), json!(group.group_id)),
            ]),
        };
        let chet_available = || {
            let response = crate::dispatch::dispatch(&home, &status_request);
            assert!(response.ok, "terminal status: {:?}", response.error);
            assert_eq!(response.result["running"], json!(false));
            response.result["chet_available"]
                .as_bool()
                .expect("Chet availability in terminal status")
        };
        let first = uuid::Uuid::new_v4().simple().to_string();
        let replacement = uuid::Uuid::new_v4().simple().to_string();
        assert!(active_chet(&home).is_err());
        assert!(!chet_available());

        let (old_connection, old_task) = open(&home, &first).await;
        assert_eq!(active_chet(&home).expect("initial lease").instance, first);
        assert!(chet_available());
        let (connection, task) = open(&home, &replacement).await;
        drop(old_connection);
        old_task.await.expect("old connection closed");
        assert_eq!(
            active_chet(&home).expect("replacement lease").instance,
            replacement
        );
        assert!(chet_available());
        drop(connection);
        task.await.expect("new connection closed");
        assert!(active_chet(&home).is_err());
        assert!(!chet_available());
    }
}
