//! One window per user: a second launch (a link clicked in another application, a file
//! opened from Explorer) hands its page to the running rustsearch and exits.
//!
//! The running instance listens on a named pipe (Windows) or a Unix socket, which only the
//! same user can write to. The name depends on the executable's path, so a development build
//! and the installed browser do not answer for each other.
//!
//! A message is one URL, already resolved by the sender: relative paths only make sense in
//! its own working directory.

use std::{
    io::{self, Read},
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};

/// Passed by "restart to update": wait for the old instance to exit, rather than handing
/// it the page.
pub const RESTARTED_ARG: &str = "--restarted";

/// How long to wait for a busy instance, or for the old one to exit after an update.
const PATIENCE: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_millis(50);
/// Longest message read (a `data:` URL can be long, but not endless).
const MAX_MESSAGE: u64 = 1 << 20;

pub enum Claim {
    /// This is the only instance. `None` if listening failed: the browser still works, and
    /// later launches open their own window.
    First(Option<Listener>),
    /// The running instance took the page: nothing left to do here.
    HandedOver,
}

/// Becomes the running instance, or hands `url` to the one there is.
pub fn claim(url: &str, restarted: bool) -> Claim {
    claim_named(&name(), url, restarted)
}

fn claim_named(name: &str, url: &str, restarted: bool) -> Claim {
    let start = Instant::now();
    loop {
        match Listener::bind(name) {
            Ok(listener) => return Claim::First(Some(listener)),
            Err(_) if restarted => {}
            Err(_) => match platform::send(name, url.as_bytes()) {
                Ok(()) => return Claim::HandedOver,
                // Another user's instance, or one running as administrator.
                Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                    return Claim::First(None);
                }
                Err(_) => {} // busy, or exiting: try both again
            },
        }
        if start.elapsed() > PATIENCE {
            eprintln!("instance: the running rustsearch does not answer");
            return Claim::First(None);
        }
        std::thread::sleep(RETRY);
    }
}

fn name() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    let user = dirs::data_local_dir().unwrap_or_default();
    let key = format!("{}\n{}", exe.display(), user.display()).to_lowercase();
    let hash = Sha256::digest(key.as_bytes());
    let hash: String = hash[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("rustsearch-{hash}")
}

pub use platform::Listener;

impl Listener {
    /// Calls `on_url` from a background thread for each page handed over.
    pub fn listen(self, on_url: impl Fn(String) + Send + 'static) {
        std::thread::spawn(move || {
            loop {
                let mut message = Vec::new();
                match self.accept(|stream| stream.take(MAX_MESSAGE).read_to_end(&mut message)) {
                    Ok(_) => {
                        // Empty: a connection closed without a message.
                        if let Ok(url) = String::from_utf8(message)
                            && !url.is_empty()
                        {
                            on_url(url);
                        }
                    }
                    Err(err) => {
                        eprintln!("instance: {err}");
                        std::thread::sleep(RETRY);
                    }
                }
            }
        });
    }
}

#[cfg(windows)]
mod platform {
    use std::{
        fs::File,
        io::{self, Read, Write},
        os::windows::{
            fs::OpenOptionsExt,
            io::{AsRawHandle, FromRawHandle},
        },
    };

    use windows::{
        Win32::{
            Foundation::{ERROR_NO_DATA, ERROR_PIPE_CONNECTED, GENERIC_WRITE, HANDLE},
            Storage::FileSystem::{
                FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_READ_ATTRIBUTES, PIPE_ACCESS_INBOUND,
                SECURITY_IDENTIFICATION,
            },
            System::Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
                GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_TYPE_BYTE, PIPE_WAIT,
            },
            UI::WindowsAndMessaging::AllowSetForegroundWindow,
        },
        core::HSTRING,
    };

    pub struct Listener(File);

    impl Listener {
        /// Fails if the pipe exists, that is, if an instance is running. Windows removes the
        /// pipe with its process, even after a crash. By default only the user (and
        /// administrators) can write to it.
        pub fn bind(name: &str) -> io::Result<Self> {
            let handle = unsafe {
                CreateNamedPipeW(
                    &HSTRING::from(path(name)),
                    PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    0,
                    64 * 1024,
                    0,
                    None,
                )
            };
            if handle.is_invalid() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(unsafe { File::from_raw_handle(handle.0) }))
        }

        pub fn accept<T>(
            &self,
            read: impl FnOnce(&mut dyn Read) -> io::Result<T>,
        ) -> io::Result<T> {
            let handle = HANDLE(self.0.as_raw_handle());
            // A launch may have connected, or even sent its page and left, before this call:
            // the message is still there to read.
            if let Err(err) = unsafe { ConnectNamedPipe(handle, None) }
                && ![ERROR_PIPE_CONNECTED, ERROR_NO_DATA]
                    .iter()
                    .any(|early| err.code() == early.to_hresult())
            {
                unsafe {
                    let _ = DisconnectNamedPipe(handle);
                }
                return Err(err.into());
            }
            let result = read(&mut &self.0);
            unsafe {
                let _ = DisconnectNamedPipe(handle);
            }
            result
        }
    }

    pub fn send(name: &str, message: &[u8]) -> io::Result<()> {
        let mut pipe = std::fs::OpenOptions::new()
            .access_mode(GENERIC_WRITE.0 | FILE_READ_ATTRIBUTES.0)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(path(name))?;
        // This process was just started by the user, so it may bring a window to the front:
        // pass that right on to the running instance.
        let mut server = 0;
        unsafe {
            if GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut server).is_ok() {
                let _ = AllowSetForegroundWindow(server);
            }
        }
        pipe.write_all(message)
    }

    fn path(name: &str) -> String {
        format!(r"\\.\pipe\{name}")
    }
}

#[cfg(unix)]
mod platform {
    use std::{
        io::{self, Read, Write},
        os::unix::net::{UnixListener, UnixStream},
        path::PathBuf,
        time::Duration,
    };

    pub struct Listener(UnixListener);

    impl Listener {
        /// Fails if an instance is listening; a socket left by a crash is replaced.
        pub fn bind(name: &str) -> io::Result<Self> {
            let path = path(name)?;
            if UnixStream::connect(&path).is_ok() {
                return Err(io::ErrorKind::AddrInUse.into());
            }
            let _ = std::fs::remove_file(&path);
            UnixListener::bind(&path).map(Self)
        }

        pub fn accept<T>(
            &self,
            read: impl FnOnce(&mut dyn Read) -> io::Result<T>,
        ) -> io::Result<T> {
            let (mut stream, _) = self.0.accept()?;
            // macOS refuses this once the sender has closed its end. Its message is then
            // complete, and reading it cannot block.
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            read(&mut stream)
        }
    }

    pub fn send(name: &str, message: &[u8]) -> io::Result<()> {
        UnixStream::connect(path(name)?)?.write_all(message)
    }

    /// In the user's own folder, which other users cannot write to.
    fn path(name: &str) -> io::Result<PathBuf> {
        let dir = dirs::data_local_dir()
            .ok_or(io::ErrorKind::NotFound)?
            .join("rustsearch");
        std::fs::create_dir_all(&dir)?;
        Ok(dir.join(format!("{name}.sock")))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn test_name(test: &str) -> String {
        format!("rustsearch-test-{test}-{}", std::process::id())
    }

    #[test]
    fn later_launches_hand_their_page_over() {
        let name = test_name("handover");
        let Claim::First(Some(listener)) = claim_named(&name, "https://first.example/", false)
        else {
            panic!("the first launch must listen");
        };
        let (sender, receiver) = mpsc::channel();
        listener.listen(move |url| sender.send(url).unwrap());

        // Several links at once, as when opening a folder of bookmarks.
        let launches: Vec<_> = (0..5)
            .map(|i| {
                let name = name.clone();
                std::thread::spawn(move || {
                    let url = format!("https://example.com/é?{i}");
                    matches!(claim_named(&name, &url, false), Claim::HandedOver)
                })
            })
            .collect();
        assert!(launches.into_iter().all(|launch| launch.join().unwrap()));

        let mut urls: Vec<_> = (0..5)
            .map(|_| receiver.recv_timeout(PATIENCE).unwrap())
            .collect();
        urls.sort();
        let expected: Vec<_> = (0..5)
            .map(|i| format!("https://example.com/é?{i}"))
            .collect();
        assert_eq!(urls, expected);
    }

    /// A launch that sends its page while the first one is still starting up.
    #[test]
    fn pages_sent_before_listening_are_kept() {
        let name = test_name("early");
        let Claim::First(Some(listener)) = claim_named(&name, "", false) else {
            panic!("the first launch must listen");
        };
        let early = claim_named(&name, "https://early.example/", false);
        assert!(matches!(early, Claim::HandedOver));
        let (sender, receiver) = mpsc::channel();
        listener.listen(move |url| sender.send(url).unwrap());
        let url = receiver.recv_timeout(PATIENCE).unwrap();
        assert_eq!(url, "https://early.example/");
    }

    #[test]
    fn a_restart_waits_for_the_old_instance() {
        let name = test_name("restart");
        let Claim::First(Some(old)) = claim_named(&name, "", false) else {
            panic!("the first launch must listen");
        };
        let exit = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(old);
        });
        let new = claim_named(&name, "https://example.com/", true);
        assert!(matches!(new, Claim::First(Some(_))));
        exit.join().unwrap();
    }
}
