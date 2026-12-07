//! Whether GitHub's releases have a newer version: asked once as the app starts and by Options →
//! General → Check now. Only says so and opens the release's page; nothing is installed.

use std::sync::Mutex;

use cdm_tools::github;

use crate::version::VERSION;

const REPO: &str = "kaan0d/custom-download-manager";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    NotAsked,
    Checking,
    Latest,
    /// The newer version's number.
    Newer(String),
    Failed,
}

static STATE: Mutex<State> = Mutex::new(State::NotAsked);

pub fn state() -> State {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set(state: State) {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = state;
}

/// The latest release's page.
pub fn page() -> String {
    github::latest_page(github::WEB, REPO)
}

/// Ask GitHub, beside the window; [`state`] has the answer.
pub fn check(rt: &tokio::runtime::Handle, ctx: &egui::Context) {
    if state() == State::Checking {
        return;
    }
    set(State::Checking);
    let ctx = ctx.clone();
    rt.spawn(async move {
        let tag = async {
            let url = url::Url::parse(&page()).ok()?;
            let client = cdm_engine::hop_client(&Default::default(), &url).ok()?;
            github::latest_tag(&client, github::WEB, REPO)
                .await
                .map_err(|e| tracing::info!("update check: {e}"))
                .ok()
        }
        .await;
        set(tag.map_or(State::Failed, |t| of_tag(&t, VERSION)));
        ctx.request_repaint();
    });
}

/// What release `tag` (`vX.Y.Z`) says to version `current`. A tag that is no version (the
/// repository's `ffmpeg` release) is nothing newer.
fn of_tag(tag: &str, current: &str) -> State {
    let numbers = |v: &str| {
        v.split('.')
            .map(str::parse)
            .collect::<Result<Vec<u32>, _>>()
            .ok()
    };
    let found = tag.strip_prefix('v').unwrap_or(tag);
    match (numbers(found), numbers(current)) {
        (Some(new), Some(old)) if new > old => State::Newer(found.to_owned()),
        _ => State::Latest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_higher_version_is_newer() {
        assert_eq!(of_tag("v0.10.0", "0.9.1"), State::Newer("0.10.0".into()));
        assert_eq!(of_tag("v0.6.0", "0.6.0"), State::Latest);
        assert_eq!(of_tag("v0.5.2", "0.6.0"), State::Latest);
        assert_eq!(of_tag("ffmpeg", "0.6.0"), State::Latest);
    }
}
