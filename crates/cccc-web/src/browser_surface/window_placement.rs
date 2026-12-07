use super::{BrowserActorIdentity, BrowserSurfaces, Session, owner::BrowserOwner};
use chromiumoxide::Page;
use chromiumoxide::browser::Browser;
use chromiumoxide::cdp::browser_protocol::browser::{GetWindowForTargetParams, WindowState};
use chromiumoxide::cdp::browser_protocol::emulation::{GetScreenInfosParams, ScreenInfo};
use chromiumoxide::cdp::browser_protocol::target::{CreateTargetParams, TargetId};
use chromiumoxide::error::CdpError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, RwLock};

const READ_BUDGET: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct WindowRect {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}

impl WindowRect {
    fn read(left: i64, top: i64, width: i64, height: i64) -> Option<Self> {
        let rect = Self {
            left: left.try_into().ok()?,
            top: top.try_into().ok()?,
            width: width.try_into().ok()?,
            height: height.try_into().ok()?,
        };
        (rect.width > 0 && rect.height > 0).then_some(rect)
    }

    fn fit(self, screens: impl Iterator<Item = (Self, bool)>) -> Option<Self> {
        let (work_area, primary) =
            screens.max_by_key(|(area, primary)| (self.overlap(*area), *primary))?;
        if !primary && self.overlap(work_area) == 0 {
            return None;
        }
        let width = self.width.min(work_area.width);
        let height = self.height.min(work_area.height);
        let rightmost = work_area.left.saturating_add(work_area.width - width);
        let bottommost = work_area.top.saturating_add(work_area.height - height);
        Some(Self {
            left: self.left.clamp(work_area.left, rightmost),
            top: self.top.clamp(work_area.top, bottommost),
            width,
            height,
        })
    }

    fn overlap(self, other: Self) -> i64 {
        fn overlap_axis(start: i32, size: i32, other_start: i32, other_size: i32) -> i64 {
            let end = (i64::from(start) + i64::from(size))
                .min(i64::from(other_start) + i64::from(other_size));
            (end - i64::from(start.max(other_start))).max(0)
        }
        overlap_axis(self.left, self.width, other.left, other.width)
            * overlap_axis(self.top, self.height, other.top, other.height)
    }

    fn apply(self, params: &mut CreateTargetParams) {
        params.left = Some(self.left.into());
        params.top = Some(self.top.into());
        params.width = Some(self.width.into());
        params.height = Some(self.height.into());
    }
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
struct Placement {
    identity: String,
    rect: WindowRect,
}

pub(super) struct WindowPlacements(PathBuf);

impl WindowPlacements {
    pub(super) fn new(home: &Path) -> Self {
        Self(home.join("state/web_model_browser/window_placements"))
    }

    fn path(&self, actor: &BrowserActorIdentity) -> Option<PathBuf> {
        if !group_component(&actor.group_id) {
            return None;
        }
        // Hash the member ID so names that differ by case stay distinct on all file systems.
        let file = format!("{:x}.json", Sha256::digest(actor.actor_id.as_bytes()));
        Some(self.0.join(&actor.group_id).join(file))
    }

    pub(super) async fn restore(
        &self,
        actor: &BrowserActorIdentity,
        identity: &str,
        screens: impl Future<Output = Option<Vec<ScreenInfo>>>,
    ) -> Option<WindowRect> {
        tokio::time::timeout(READ_BUDGET, async {
            let placement = read_placement(&self.path(actor)?).await?;
            if placement.identity != identity
                || placement.rect.width <= 0
                || placement.rect.height <= 0
            {
                return None;
            }
            placement
                .rect
                .fit(screens.await?.into_iter().filter_map(|screen| {
                    let area = WindowRect::read(
                        screen.avail_left,
                        screen.avail_top,
                        screen.avail_width,
                        screen.avail_height,
                    )?;
                    Some((area, screen.is_primary))
                }))
        })
        .await
        .ok()
        .flatten()
    }

    async fn save(&self, actor: &BrowserActorIdentity, placement: Placement) -> io::Result<()> {
        let Some(path) = self.path(actor) else {
            return Ok(());
        };
        if read_placement(&path).await.as_ref() == Some(&placement) {
            return Ok(());
        }
        tokio::task::spawn_blocking(move || cccc_core::fs::write_json(&path, &placement))
            .await
            .map_err(io::Error::other)?
    }

    async fn prune(&self, active_groups: &HashSet<String>) {
        let Ok(mut directories) = tokio::fs::read_dir(&self.0).await else {
            return;
        };
        while let Ok(Some(directory)) = directories.next_entry().await {
            let Ok(group) = directory.file_name().into_string() else {
                continue;
            };
            if group_component(&group)
                && !active_groups.contains(&group)
                && directory.file_type().await.is_ok_and(|kind| kind.is_dir())
                && let Err(error) = tokio::fs::remove_dir_all(directory.path()).await
                && error.kind() != io::ErrorKind::NotFound
            {
                tracing::debug!(%error, "unable to remove retired browser window positions");
            }
        }
    }
}

pub(super) async fn current_screens(browser: &Browser) -> Option<Vec<ScreenInfo>> {
    Some(
        browser
            .execute(GetScreenInfosParams::default())
            .await
            .ok()?
            .result
            .screen_infos,
    )
}

pub(super) async fn new_shared_window(
    browser: &Browser,
    background: bool,
    placement: Option<WindowRect>,
) -> Result<Page, CdpError> {
    let mut params = CreateTargetParams::new("about:blank");
    params.new_window = Some(true);
    params.background = Some(background);
    if let Some(rect) = placement {
        let mut positioned = params.clone();
        rect.apply(&mut positioned);
        // An explicit CreateTarget refusal means there is no new window. A
        // timeout can come after creation, so retrying then could open two.
        match browser.new_page(positioned).await {
            Err(CdpError::Chrome(_)) => {}
            outcome => return outcome,
        }
    }
    browser.new_page(params).await
}

fn group_component(group: &str) -> bool {
    group.starts_with("g_")
        && group
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

async fn read_placement(path: &Path) -> Option<Placement> {
    serde_json::from_slice(&tokio::fs::read(path).await.ok()?).ok()
}

struct Observation {
    key: String,
    actor: BrowserActorIdentity,
    identity: String,
    owner: Arc<RwLock<BrowserOwner>>,
    target: TargetId,
    position: Arc<Mutex<Option<WindowRect>>>,
}

async fn read_rect(owner: &RwLock<BrowserOwner>, target: TargetId) -> Option<WindowRect> {
    tokio::time::timeout(READ_BUDGET, async {
        let owner = owner.read().await;
        let params = GetWindowForTargetParams::builder()
            .target_id(target)
            .build();
        let bounds = owner.browser.execute(params).await.ok()?.result.bounds;
        if bounds.window_state != Some(WindowState::Normal) {
            return None;
        }
        WindowRect::read(bounds.left?, bounds.top?, bounds.width?, bounds.height?)
    })
    .await
    .ok()
    .flatten()
}

impl BrowserSurfaces {
    pub(super) fn watch_window_position(&self, session: &mut Session) {
        if self.window_placements.is_none()
            || !session.is_system_browser
            || !session.shared_browser
            || session.actor.is_none()
            || !session.metadata["actor_identity"].is_string()
        {
            return;
        }
        let position = Arc::new(Mutex::new(None));
        session.window_position = Some(Arc::clone(&position));
        let owner = Arc::clone(&session.owner);
        let target = session.page.target_id().clone();
        // Observe the initial position without waiting for it to open the page.
        // A fallback or the window manager's adjustment cannot replace a saved placement.
        tokio::spawn(async move {
            if let Some(rect) = read_rect(&owner, target).await {
                position.lock().await.get_or_insert(rect);
            }
        });
    }

    pub(crate) async fn observe_window_placements(&self, groups: &HashSet<String>) {
        let Some(layouts) = &self.window_placements else {
            return;
        };
        layouts.prune(groups).await;
        let samples: Vec<_> = self
            .sessions
            .lock()
            .await
            .iter()
            .filter_map(|(key, session)| {
                let actor = session.actor.as_ref()?;
                let identity = session.metadata["actor_identity"].as_str()?;
                let position = session.window_position.as_ref()?;
                groups.contains(&actor.group_id).then(|| Observation {
                    key: key.clone(),
                    actor: actor.clone(),
                    identity: identity.to_owned(),
                    owner: Arc::clone(&session.owner),
                    target: session.page.target_id().clone(),
                    position: Arc::clone(position),
                })
            })
            .collect();

        futures_util::future::join_all(samples.into_iter().map(|sample| async move {
            let Some(rect) = read_rect(&sample.owner, sample.target.clone()).await else {
                return;
            };
            if *sample.position.lock().await.get_or_insert(rect) == rect {
                return;
            }
            let still_owned = self
                .sessions
                .lock()
                .await
                .get(&sample.key)
                .is_some_and(|session| {
                    Arc::ptr_eq(&session.owner, &sample.owner)
                        && session.page.target_id() == &sample.target
                        && session.metadata["actor_identity"] == sample.identity
                });
            if still_owned {
                match layouts
                    .save(
                        &sample.actor,
                        Placement {
                            identity: sample.identity,
                            rect,
                        },
                    )
                    .await
                {
                    Ok(()) => *sample.position.lock().await = Some(rect),
                    Err(error) => {
                        tracing::debug!(%error, "unable to remember browser window position")
                    }
                }
            }
        }))
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i64, top: i64, width: i64, height: i64) -> WindowRect {
        WindowRect::read(left, top, width, height).expect("valid fixture rectangle")
    }

    fn actor(group_id: &str, actor_id: &str) -> BrowserActorIdentity {
        BrowserActorIdentity {
            group_id: group_id.into(),
            actor_id: actor_id.into(),
            actor_created_at: "original".into(),
        }
    }

    #[test]
    fn fits_the_matching_work_area_and_falls_back_to_the_primary_screen() {
        let primary = rect(0, 40, 1024, 728);
        let secondary = rect(-1200, 0, 1200, 900);
        let screens = [(primary, true), (secondary, false)];
        let negative = rect(-900, 65, 600, 480);
        assert_eq!(negative.fit(screens.into_iter()), Some(negative));
        assert_eq!(
            rect(-430, 700, 600, 410).fit(screens.into_iter()),
            Some(rect(-600, 490, 600, 410))
        );

        let disconnected = [(primary, true)];
        assert_eq!(
            negative.fit(disconnected.into_iter()),
            Some(rect(0, 65, 600, 480))
        );
        assert_eq!(
            rect(3000, 1200, 1600, 1000).fit(disconnected.into_iter()),
            Some(primary)
        );
        assert!(negative.fit(std::iter::empty()).is_none());
        assert!(WindowRect::read(0, 0, 0, 10).is_none());
        assert!(WindowRect::read(i64::MAX, 0, 20, 20).is_none());
    }

    #[tokio::test]
    async fn stale_generations_and_deleted_groups_do_not_reuse_positions() {
        let home = tempfile::tempdir().expect("isolated home");
        let layouts = WindowPlacements::new(home.path());
        let retired = actor("g_retired", "first");
        let current = actor("g_current", "First");
        let lower_case = actor("g_current", "first");
        assert_ne!(layouts.path(&current), layouts.path(&lower_case));
        for target in [&retired, &current] {
            layouts
                .save(
                    target,
                    Placement {
                        identity: "WebModel:original".into(),
                        rect: rect(125, 60, 600, 480),
                    },
                )
                .await
                .expect("save position");
        }
        assert!(
            layouts
                .restore(&current, "WebModel:replacement", async {
                    panic!("replacement must not query Chrome")
                })
                .await
                .is_none()
        );
        layouts
            .prune(&HashSet::from([current.group_id.clone()]))
            .await;
        assert!(
            !layouts
                .path(&retired)
                .expect("retired member path")
                .exists()
        );
        assert!(
            layouts
                .path(&current)
                .expect("current member path")
                .exists()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn cold_chrome_restores_each_members_window_inside_the_new_work_area() {
        use chromiumoxide::cdp::browser_protocol::browser::{
            Bounds, SetWindowBoundsParams, WindowId,
        };

        let Some(_chrome_guard) = super::super::chrome_test_guard().await else {
            return;
        };
        if super::super::system_browser_path().is_none() || !Path::new("/usr/bin/Xvfb").is_file() {
            return;
        }
        let (url, server) =
            super::super::browser_surface_tests::local_page("Window position fixture").await;
        let home = tempfile::tempdir().expect("isolated home");
        let profile = home.path().join("profile");
        let before = BrowserSurfaces::with_window_placements(home.path());
        let after = BrowserSurfaces::with_window_placements(home.path());
        let fixtures = [
            (
                "web-model::g_windows::first",
                rect(110, 75, 640, 480),
                rect(110, 75, 640, 480),
            ),
            (
                "web-model::g_windows::second",
                rect(710, 125, 640, 500),
                rect(384, 125, 640, 500),
            ),
        ];

        async fn window(
            manager: &BrowserSurfaces,
            key: &str,
        ) -> (Arc<RwLock<BrowserOwner>>, WindowId, WindowRect) {
            let session = manager
                .sessions
                .lock()
                .await
                .get(key)
                .expect("registered window")
                .clone();
            let params = GetWindowForTargetParams::builder()
                .target_id(session.page.target_id().clone())
                .build();
            let data = session
                .owner
                .read()
                .await
                .browser
                .execute(params)
                .await
                .expect("window bounds")
                .result;
            let bounds = data.bounds;
            assert_eq!(bounds.window_state, Some(WindowState::Normal));
            let measured = rect(
                bounds.left.expect("window left"),
                bounds.top.expect("window top"),
                bounds.width.expect("window width"),
                bounds.height.expect("window height"),
            );
            (session.owner, data.window_id, measured)
        }

        for (key, _, _) in fixtures {
            before
                .ensure_open_shared_actor(
                    key,
                    &profile,
                    &url,
                    (1366, 900),
                    "WebModel:original",
                    "original",
                )
                .await
                .expect("open original window");
        }
        let groups = HashSet::from(["g_windows".to_owned()]);
        before.observe_window_placements(&groups).await;
        let layouts = before
            .window_placements
            .as_ref()
            .expect("window state enabled");
        let second_path = layouts
            .path(&actor("g_windows", "second"))
            .expect("second member path");
        assert!(
            !second_path.exists(),
            "opening alone does not save a position"
        );
        for (key, position, _) in fixtures {
            let (owner, id, _) = window(&before, key).await;
            let bounds = Bounds::builder()
                .left(position.left as i64)
                .top(position.top as i64)
                .width(position.width as i64)
                .height(position.height as i64)
                .build();
            owner
                .read()
                .await
                .browser
                .execute(SetWindowBoundsParams::new(id, bounds))
                .await
                .expect("move fixture window");
            assert_eq!(window(&before, key).await.2, position);
        }
        before.observe_window_placements(&groups).await;
        before.shutdown_all().await.expect("cold stop");

        for (key, _, expected) in fixtures {
            after
                .ensure_open_shared_actor(
                    key,
                    &profile,
                    &url,
                    (1024, 768),
                    "WebModel:original",
                    "original",
                )
                .await
                .expect("open restored window");
            assert_eq!(window(&after, key).await.2, expected);
        }
        let first = window(&after, fixtures[0].0).await;
        let second = window(&after, fixtures[1].0).await;
        assert!(Arc::ptr_eq(&first.0, &second.0));
        assert_ne!(first.1, second.1);
        after.observe_window_placements(&groups).await;
        assert_eq!(
            read_placement(&second_path)
                .await
                .expect("saved second placement")
                .rect,
            fixtures[1].1,
            "automatically fitting a new work area leaves the saved position alone"
        );

        // With the saved entries present, stall both screen queries. Each
        // fallback still creates an actual Chrome window on this same owner.
        {
            let layouts = after
                .window_placements
                .as_ref()
                .expect("window state enabled");
            let owner = first.0.read().await;
            let mut defaults = Vec::new();
            for actor_id in ["first", "second"] {
                let requested = std::cell::Cell::new(false);
                let started = tokio::time::Instant::now();
                let placement = layouts
                    .restore(&actor("g_windows", actor_id), "WebModel:original", async {
                        requested.set(true);
                        std::future::pending().await
                    })
                    .await;
                assert!(requested.get() && placement.is_none());
                assert!(started.elapsed() < Duration::from_secs(2));
                let page = new_shared_window(&owner.browser, true, placement)
                    .await
                    .expect("open with default placement");
                defaults.push(page.target_id().clone());
            }
            assert_ne!(defaults[0], defaults[1]);
        }
        after.shutdown_all().await.expect("close restored windows");
        server.abort();
    }
}
