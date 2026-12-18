//! Discord Rich Presence: shows "Playing rustsearch" on the user's Discord profile.
//!
//! Runs on its own thread so the browser never waits on Discord. If Discord is not running,
//! or is restarted, the thread keeps retrying in the background. The browsed pages are never
//! sent to Discord.

use std::{
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use discord_rich_presence::{
    DiscordIpc, DiscordIpcClient,
    activity::{Activity, Assets, Button, Timestamps},
};

/// Discord application ID (Developer Portal → rustsearch → General Information).
const APPLICATION_ID: &str = "1583596173326024706";

pub const GITHUB_URL: &str = "https://github.com/RazorResearch/rustsearch";

/// Icon shown in the presence. Discord loads it by URL, so it is only visible once
/// `assets/icon.png` is pushed to the `main` branch.
const ICON_URL: &str =
    "https://raw.githubusercontent.com/RazorResearch/rustsearch/main/assets/icon.png";

const DETAILS: &str = "⚡ Le navigateur le plus rapide du web";
const STATE: &str = "Ultra léger en RAM · 100 % Rust 🦀";
const ICON_TEXT: &str = "rustsearch — rapide, léger, écrit en Rust";
const BUTTON_LABEL: &str = "⭐ Voir sur GitHub";

const RETRY_DELAY: Duration = Duration::from_secs(15);

/// Starts the Rich Presence thread.
pub fn start() {
    let started_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);

    let spawned = thread::Builder::new()
        .name("discord-rpc".into())
        .spawn(move || run(started_at));
    if let Err(err) = spawned {
        eprintln!("discord: could not start thread: {err}");
    }
}

fn run(started_at: i64) {
    let mut client = DiscordIpcClient::new(APPLICATION_ID);
    let mut connected = false;

    loop {
        if !connected {
            connected = client.connect().is_ok();
            if connected {
                eprintln!("discord: connected");
            }
        }
        // Setting the activity again every few seconds also detects a closed Discord.
        if connected && client.set_activity(activity(started_at)).is_err() {
            let _ = client.close();
            connected = false;
        }
        thread::sleep(RETRY_DELAY);
    }
}

fn activity(started_at: i64) -> Activity<'static> {
    Activity::new()
        .details(DETAILS)
        .state(STATE)
        .timestamps(Timestamps::new().start(started_at))
        .assets(
            Assets::new()
                .large_image(ICON_URL)
                .large_text(ICON_TEXT)
                .large_url(GITHUB_URL),
        )
        .buttons(vec![Button::new(BUTTON_LABEL, GITHUB_URL)])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Discord rejects the whole presence if a field is too long.
    #[test]
    fn texts_fit_discord_limits() {
        assert!(DETAILS.chars().count() <= 128);
        assert!(STATE.chars().count() <= 128);
        assert!(ICON_TEXT.chars().count() <= 128);
        assert!(BUTTON_LABEL.chars().count() <= 32);
    }
}
