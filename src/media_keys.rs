use std::sync::mpsc;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum MediaKeyAction {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    SeekTo(u64),
    SetShuffle(bool),
}

#[derive(Debug, Clone)]
pub enum MediaUpdate {
    State {
        title: Option<String>,
        artist: Option<String>,
        album: Option<String>,
        cover_url: Option<String>,
        duration_ms: Option<u64>,
        progress_ms: Option<u64>,
        is_playing: bool,
        shuffle: bool,
    },
    Shutdown,
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
mod imp {
    use super::{MediaKeyAction, MediaUpdate};
    use objc::{class, msg_send, sel, sel_impl};
    use souvlaki::{
        MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition,
        PlatformConfig,
    };
    use std::ffi::c_void;
    use std::sync::mpsc;
    use std::time::Duration;

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopDefaultMode: *const c_void;
        fn CFRunLoopRunInMode(
            mode: *const c_void,
            seconds: f64,
            return_after_source_handled: u8,
        ) -> i32;
    }

    fn init_headless_nsapp() {
        unsafe {
            let app: *mut objc::runtime::Object = msg_send![class!(NSApplication), sharedApplication];
            // NSApplicationActivationPolicyProhibited = 2 (no Dock icon, no menu bar takeover)
            let _: bool = msg_send![app, setActivationPolicy: 2isize];
            let _: () = msg_send![app, finishLaunching];
        }
    }

    pub fn run_media_loop<F>(
        update_rx: mpsc::Receiver<MediaUpdate>,
        on_action: F,
    ) where
        F: Fn(MediaKeyAction) + Send + 'static,
    {
        init_headless_nsapp();

        let config = PlatformConfig {
            dbus_name: "surco",
            display_name: "Surco",
            hwnd: None,
        };

        let mut controls = match MediaControls::new(config) {
            Ok(c) => Some(c),
            Err(_) => None,
        };

        if let Some(ref mut c) = controls {
            let _ = c.attach(move |ev| {
                let action = match ev {
                    MediaControlEvent::Play => Some(MediaKeyAction::Play),
                    MediaControlEvent::Pause => Some(MediaKeyAction::Pause),
                    MediaControlEvent::Toggle => Some(MediaKeyAction::Toggle),
                    MediaControlEvent::Next => Some(MediaKeyAction::Next),
                    MediaControlEvent::Previous => Some(MediaKeyAction::Previous),
                    MediaControlEvent::Stop => Some(MediaKeyAction::Stop),
                    MediaControlEvent::SetPosition(pos) => {
                        Some(MediaKeyAction::SeekTo(pos.0.as_millis() as u64))
                    }
                    MediaControlEvent::SetShuffle(enabled) => {
                        Some(MediaKeyAction::SetShuffle(enabled))
                    }
                    _ => None,
                };
                if let Some(act) = action {
                    on_action(act);
                }
            });
            let _ = c.set_playback(MediaPlayback::Stopped);
        }

        let mut last_meta_key: Option<(String, String, String, Option<String>)> = None;

        loop {
            let mut should_exit = false;
            loop {
                match update_rx.try_recv() {
                    Ok(MediaUpdate::Shutdown) | Err(mpsc::TryRecvError::Disconnected) => {
                        should_exit = true;
                        break;
                    }
                    Ok(MediaUpdate::State {
                        title,
                        artist,
                        album,
                        cover_url,
                        duration_ms,
                        progress_ms,
                        is_playing,
                        shuffle,
                    }) => {
                        if let Some(ref mut c) = controls {
                            if let Some(ref t) = title {
                                let a = artist.clone().unwrap_or_default();
                                let al = album.clone().unwrap_or_default();
                                let key = (t.clone(), a.clone(), al.clone(), cover_url.clone());
                                if last_meta_key.as_ref() != Some(&key) {
                                    let _ = c.set_metadata(MediaMetadata {
                                        title: Some(t.as_str()),
                                        artist: Some(a.as_str()),
                                        album: Some(al.as_str()),
                                        cover_url: cover_url.as_deref(),
                                        duration: duration_ms.map(Duration::from_millis),
                                    });
                                    last_meta_key = Some(key);
                                }
                                let progress =
                                    progress_ms.map(|ms| MediaPosition(Duration::from_millis(ms)));
                                let pb = if is_playing {
                                    MediaPlayback::Playing { progress }
                                } else {
                                    MediaPlayback::Paused { progress }
                                };
                                let _ = c.set_playback(pb);
                                let _ = c.set_shuffle(Some(shuffle));
                            } else {
                                last_meta_key = None;
                                let _ = c.set_playback(MediaPlayback::Stopped);
                            }
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }

            if should_exit {
                break;
            }

            // Pump macOS CFRunLoop so MPRemoteCommandCenter delivers F7/F8/F9 & headphone events
            unsafe {
                CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, 1);
            }
        }

        if let Some(mut c) = controls {
            let _ = c.set_playback(MediaPlayback::Stopped);
            let _ = c.detach();
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::{MediaKeyAction, MediaUpdate};
    use std::sync::mpsc;

    pub fn run_media_loop<F>(update_rx: mpsc::Receiver<MediaUpdate>, _on_action: F)
    where
        F: Fn(MediaKeyAction) + Send + 'static,
    {
        while let Ok(msg) = update_rx.recv() {
            if matches!(msg, MediaUpdate::Shutdown) {
                break;
            }
        }
    }
}

pub fn run_media_loop<F>(update_rx: mpsc::Receiver<MediaUpdate>, on_action: F)
where
    F: Fn(MediaKeyAction) + Send + 'static,
{
    imp::run_media_loop(update_rx, on_action);
}

#[allow(dead_code)]
fn _keep_duration_import(_: Duration) {}
