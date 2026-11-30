//! One bounded duplex TLS channel per approved Group pair; the durable outbox is shared.
use crate::dispatch_concurrency::DispatchLocks;
use cccc_contracts::{DaemonRequest, connect::ConnectPeerRequest, direct::*};
use cccc_core::{HomeLayout, direct, instance_identity::InstanceIdentity};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::{Mutex, Semaphore, mpsc, oneshot},
    task::JoinSet,
    time::Instant,
};

#[path = "direct_channel_retry.rs"]
mod retry;
use retry::RetryState;

#[path = "direct_channel_frames.rs"]
mod frames;
use frames::{Frame, MAX_FRAME, read, write};
#[path = "direct_channel_handshake.rs"]
mod handshake;
use handshake::{accept, dial};
#[cfg(test)]
#[path = "direct_channel_lifecycle_tests.rs"]
mod lifecycle_tests;
#[cfg(test)]
#[path = "direct_channel_shared_tests.rs"]
mod shared_tests;
#[cfg(test)]
#[path = "direct_channel_tests.rs"]
mod tests;
type Job = (ConnectPeerRequest, oneshot::Sender<Result<Value, String>>);
enum TaskOutcome {
    Dial {
        id: String,
        retry: RetryState,
        result: Result<(), String>,
    },
    Accept {
        id: Option<String>,
        result: Result<(), String>,
    },
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct ChannelTelemetry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connected_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_rx_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_tx_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_exchange_ok_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_exchange_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_exchange_error_at: Option<String>,
}

#[derive(Clone, Default)]
pub(crate) struct Channels(
    pub(super) Arc<Mutex<HashMap<String, mpsc::Sender<Job>>>>,
    Arc<Mutex<HashMap<String, ChannelTelemetry>>>,
);
impl Channels {
    pub(crate) async fn record_connected(&self, id: &str) {
        let now = cccc_contracts::utc_now();
        let mut telemetry = self.1.lock().await;
        let entry = telemetry.entry(id.to_owned()).or_default();
        entry.connected_at = Some(now.clone());
        entry.last_rx_at = Some(now.clone());
        entry.last_tx_at = Some(now);
    }

    pub(crate) async fn record_rx(&self, id: &str) {
        let mut telemetry = self.1.lock().await;
        telemetry.entry(id.to_owned()).or_default().last_rx_at = Some(cccc_contracts::utc_now());
    }

    pub(crate) async fn record_tx(&self, id: &str) {
        let mut telemetry = self.1.lock().await;
        telemetry.entry(id.to_owned()).or_default().last_tx_at = Some(cccc_contracts::utc_now());
    }

    pub(crate) async fn record_exchange_ok(&self, id: &str) {
        let mut telemetry = self.1.lock().await;
        let entry = telemetry.entry(id.to_owned()).or_default();
        entry.last_exchange_ok_at = Some(cccc_contracts::utc_now());
        entry.last_exchange_error = None;
        entry.last_exchange_error_at = None;
    }

    pub(crate) async fn record_exchange_error(&self, id: &str, error: &str) {
        let mut telemetry = self.1.lock().await;
        let entry = telemetry.entry(id.to_owned()).or_default();
        entry.last_exchange_error = Some(error.chars().take(512).collect());
        entry.last_exchange_error_at = Some(cccc_contracts::utc_now());
    }

    async fn telemetry_snapshot(
        &self,
        valid_ids: &std::collections::HashSet<&str>,
    ) -> HashMap<String, ChannelTelemetry> {
        let mut telemetry = self.1.lock().await;
        telemetry.retain(|id, _| valid_ids.contains(id.as_str()));
        telemetry.clone()
    }

    pub async fn exchange(&self, request: ConnectPeerRequest) -> Result<Value, String> {
        let id = request
            .proof
            .connection_id
            .as_deref()
            .ok_or("missing direct connection")?
            .to_owned();
        let result = async {
            let sender = self
                .0
                .lock()
                .await
                .get(&id)
                .cloned()
                .ok_or("Direct peer is offline")?;
            let (tx, rx) = oneshot::channel();
            sender
                .try_send((request, tx))
                .map_err(|_| "Direct channel is busy or closed")?;
            tokio::time::timeout(Duration::from_secs(10), rx)
                .await
                .map_err(|_| "Direct request timed out")?
                .map_err(|_| "Direct channel closed")?
        }
        .await;
        if let Err(error) = &result {
            self.record_exchange_error(&id, error).await;
        }
        result
    }
}
pub(crate) async fn run(home: HomeLayout, locks: DispatchLocks, channels: Channels) {
    let mut listener: Option<tokio::net::TcpListener> = None;
    let mut configured = None;
    let mut dialing = HashMap::new();
    let mut retries: HashMap<String, RetryState> = HashMap::new();
    let mut work: JoinSet<TaskOutcome> = JoinSet::new();
    let mut errors = serde_json::Map::new();
    let permits = Arc::new(Semaphore::new(64));
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            Some(result)=work.join_next_with_id(), if !work.is_empty() => {
                let task=result.as_ref().map_or_else(|e|e.id(),|(id,_)|*id);
                dialing.retain(|_,(id,_)|*id!=task);
                match result {
                    Ok((_, TaskOutcome::Dial { id, mut retry, result })) => {
                        let awaiting_expired=direct::load(&home).is_ok_and(|store|store.relations.iter().any(|r|r.id==id && r.state==DirectState::Pending && !direct::unexpired(&r.expires_at)));
                        retry.completed(Instant::now(),result.is_ok(),awaiting_expired);
                        retries.insert(id.clone(),retry);
                        match result {Ok(())=>{errors.remove(&id);},Err(error)=>{errors.insert(id,json!(error));}}
                    }
                    Ok((_, TaskOutcome::Accept { id: Some(id), result })) => {
                        match result {Ok(())=>{errors.remove(&id);},Err(error)=>{errors.insert(id,json!(error));}}
                    }
                    _ => {}
                }
            }
            incoming=async { match &listener { Some(listener)=>listener.accept().await, None=>std::future::pending().await } } => {
                if let Ok((stream,_))=incoming && let Ok(permit)=permits.clone().try_acquire_owned() {
                    let home=home.clone(); let locks=locks.clone(); let channels=channels.clone();
                    work.spawn(async move {
                        let _permit=permit;
                        let (id, result) = accept(home,locks,channels,stream).await;
                        TaskOutcome::Accept { id, result }
                    });
                }
            }
            _=tick.tick()=> {
                let Ok(store)=direct::load(&home) else { continue; };
                let desired=store.listener.as_ref().map(|l|l.bind.clone());
                if desired!=configured { listener=None; configured=desired.clone(); }
                let mut listener_error=None;
                if listener.is_none() && let Some(bind)=&desired {
                    match tokio::net::TcpListener::bind(bind).await {
                        Ok(bound)=>listener=Some(bound), Err(e)=>listener_error=Some(e.to_string()),
                    }
                }
                let mut keep=std::collections::HashSet::new();
                for relation in &store.relations {
                    if relation.invitation.is_none() || !matches!(relation.state, DirectState::Pending | DirectState::Active) || !direct::current(&home,&relation.local).unwrap_or(false) { continue; }
                    keep.insert(relation.id.clone());
                    if dialing.contains_key(&relation.id) || retries.get(&relation.id).is_some_and(|retry|!retry.ready(Instant::now())) { continue; }
                    let relation=relation.clone();let id=relation.id.clone();let home=home.clone();let locks=locks.clone();let channels=channels.clone();
                    let mut retry=retries.remove(&id).unwrap_or_default();
                    let handle=work.spawn(async move {
                        let id=relation.id.clone();
                        let result=dial(home,locks,channels,relation,&mut retry).await;
                        TaskOutcome::Dial { id, retry, result }
                    });
                    dialing.insert(id,(handle.id(),handle));
                }
                dialing.retain(|id,(_,task)| { if keep.contains(id) {true} else {task.abort();false} });
                retries.retain(|id,_|keep.contains(id));
                let online={let mut channels=channels.0.lock().await;channels.retain(|_,s|!s.is_closed());channels.keys().cloned().collect::<Vec<_>>()};
                let online_set: std::collections::HashSet<&str> = online.iter().map(String::as_str).collect();
                let valid_ids: std::collections::HashSet<&str> = store.relations.iter().map(|r| r.id.as_str()).collect();
                errors.retain(|id,_|valid_ids.contains(id.as_str()) && !online_set.contains(id.as_str()));
                let channel_telemetry = channels.telemetry_snapshot(&valid_ids).await;
                if store.listener.is_none() && store.relations.is_empty() {continue;}
                let status=json!({"checked_at":cccc_contracts::utc_now(),"listener":listener.is_some(),"bind":desired,"error":listener_error,"online":online,"errors":errors,"channels":channel_telemetry});
                let _=cccc_core::fs::write_secret_json(&home.root().join("state/connect/direct_status.json"),&status);
            }
        }
    }
}

async fn channel<S>(
    home: HomeLayout,
    locks: DispatchLocks,
    channels: Channels,
    id: String,
    peer: String,
    stream: S,
) -> Result<(), String>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (sender, mut jobs) = mpsc::channel::<Job>(4);
    {
        let mut all = channels.0.lock().await;
        if all.get(&id).is_some_and(|sender| !sender.is_closed()) {
            return Err("Direct channel already connected".into());
        }
        all.insert(id.clone(), sender.clone());
    }
    channels.record_connected(&id).await;
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (incoming_tx, mut incoming) = mpsc::channel(2);
    let mut tasks = JoinSet::new();
    tasks.spawn(async move {
        loop {
            let frame = tokio::time::timeout(
                Duration::from_secs(45),
                read::<Frame>(&mut reader, MAX_FRAME),
            )
            .await;
            let frame = frame.unwrap_or_else(|_| Err("Direct peer heartbeat timed out".into()));
            let failed = frame.is_err();
            if incoming_tx.send(frame).await.is_err() || failed {
                break;
            }
        }
    });
    let mut handlers = JoinSet::new();
    let mut pending: HashMap<String, oneshot::Sender<Result<Value, String>>> = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let mut pulse = 0;
    let result=async {
        loop {
            tokio::select! {
                _=tick.tick()=> {
                    direct::binding(&home,&peer,&id)?;
                    let store=direct::load(&home).map_err(|e|e.to_string())?;
                    if store.listener.is_none() && store.relations.iter().any(|r|r.id==id && r.invitation.is_none()) {return Err("Direct listener is disabled".into());}
                    pending.retain(|_,reply|!reply.is_closed());
                    pulse+=1;
                    if pulse%5==0 {
                        write(&mut writer,&Frame::Ping).await?;
                        channels.record_tx(&id).await;
                    }
                }
                job=jobs.recv()=> {
                    let Some((request,reply))=job else {break;};
                    if pending.len()>=4 { let _=reply.send(Err("Direct channel is busy".into())); continue; }
                    direct::binding(&home,&peer,&id)?;
                    let request_id=request.proof.request_id.clone();
                    write(&mut writer,&Frame::Request{request:Box::new(request)}).await?;
                    channels.record_tx(&id).await;
                    pending.insert(request_id,reply);
                }
                Some(result)=handlers.join_next(), if !handlers.is_empty()=> {
                    let (request_id,response)=result.map_err(|_|"Direct operation worker failed")?;
                    write(&mut writer,&Frame::Response{id:request_id,response}).await?;
                    channels.record_tx(&id).await;
                }
                frame=incoming.recv()=> {
                    let frame=frame.ok_or("Direct reader stopped")??;
                    channels.record_rx(&id).await;
                    match frame {
                        Frame::Ping=>{},
                        Frame::Response{id,response}=>{if let Some(reply)=pending.remove(&id) {let _=reply.send(Ok(response));}},
                        Frame::Request{request}=> {
                            if request.proof.source_instance_id!=peer || request.proof.connection_id.as_deref()!=Some(id.as_str()) {return Err("Direct request is outside its channel".into());}
                            cccc_core::connect_peer::authenticate(&home,&request)?;
                            if handlers.len()>=4 {return Err("Direct peer exceeded operation concurrency".into());}
                            let home=home.clone();let locks=locks.clone();
                            handlers.spawn(async move {
                                let id=request.proof.request_id.clone();
                                let args=json!({"group_id":request.operation.target_group_id(),"envelope":request});
                                let request=DaemonRequest{v:1,op:"connect_peer_receive".into(),args:args.as_object().expect("object").clone()};
                                let permit=locks.acquire(&request).await;
                                let response=tokio::task::spawn_blocking(move || {let _permit=permit;crate::dispatch::dispatch(&home,&request)}).await;
                                (id,response.ok().and_then(|r|serde_json::to_value(r).ok()).unwrap_or(Value::Null))
                            });
                        }
                    }
                }
            }
        }
        Ok(())
    }.await;
    let mut all = channels.0.lock().await;
    if all
        .get(&id)
        .is_some_and(|current| current.same_channel(&sender))
    {
        all.remove(&id);
    }
    result
}
