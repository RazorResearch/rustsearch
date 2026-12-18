//! Downloads the filter lists and compiles them into an adblock engine, off the UI thread.
//!
//! The compiled engine is cached on disk, so later launches are protected within a moment:
//! the cache is sent first, and the lists are downloaded again when it is older than
//! [`MAX_AGE`].

use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, SystemTime},
};

use adblock::{Engine, FilterSet, lists::ParseOptions};

/// Filter lists used by the shields: ads, then trackers.
const LISTS: &[&str] = &[
    "https://easylist.to/easylist/easylist.txt",
    "https://easylist.to/easylist/easyprivacy.txt",
];

const MAX_AGE: Duration = Duration::from_secs(4 * 24 * 60 * 60);

/// Starts the loader thread. `on_ready` receives a serialized engine (see
/// [`super::Shields::set_engine`]), possibly twice: from the cache, then freshly built.
pub fn spawn_loader(on_ready: impl Fn(Vec<u8>) + Send + 'static) {
    let spawned = thread::Builder::new()
        .name("shields-lists".into())
        .spawn(move || {
            let cache = cache_path();
            let cached = cache.as_ref().and_then(|path| {
                let bytes = fs::read(path).ok()?;
                let age = fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()?;
                Some((bytes, age))
            });

            let fresh_enough = cached.as_ref().is_some_and(|(_, age)| *age < MAX_AGE);
            if let Some((bytes, _)) = cached {
                on_ready(bytes);
            }
            if fresh_enough {
                return;
            }

            match build_engine() {
                Ok(bytes) => {
                    if let Some(path) = &cache {
                        if let Some(dir) = path.parent() {
                            let _ = fs::create_dir_all(dir);
                        }
                        if let Err(err) = fs::write(path, &bytes) {
                            eprintln!("shields: could not cache filter engine: {err}");
                        }
                    }
                    on_ready(bytes);
                }
                Err(err) => eprintln!("shields: could not update filter lists: {err}"),
            }
        });
    if let Err(err) = spawned {
        eprintln!("shields: could not start loader thread: {err}");
    }
}

fn build_engine() -> anyhow::Result<Vec<u8>> {
    let started = SystemTime::now();
    let mut filters = FilterSet::new(false);
    for url in LISTS {
        let text = ureq::get(*url).call()?.body_mut().read_to_string()?;
        filters.add_filter_list(text, ParseOptions::default());
    }
    let engine = Engine::new_with_filter_set(filters);
    let bytes = engine.serialize();
    eprintln!(
        "shields: filter lists compiled in {:.1?}",
        started.elapsed().unwrap_or_default()
    );
    Ok(bytes)
}

fn cache_path() -> Option<PathBuf> {
    Some(
        dirs::cache_dir()?
            .join("rustsearch")
            .join("adblock-engine.dat"),
    )
}
