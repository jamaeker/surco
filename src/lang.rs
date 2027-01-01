//! Interface language. Both texts live side by side at each call site:
//! `t!("Hola", "Hello")` for plain text and `tf!("Hola {x}", "Hello {x}")` for formatted text.

use crate::config;
use anyhow::{Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Es => "es",
            Lang::En => "en",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "es" => Ok(Lang::Es),
            "en" => Ok(Lang::En),
            other => bail!("Idioma no válido / Invalid language: «{other}» (es, en)"),
        }
    }

    /// Spanish for a Spanish locale such as `es_ES.UTF-8`, English for any other.
    fn from_locale(locale: &str) -> Self {
        let code = locale.split(['_', '-', '.']).next().unwrap_or("");
        if code.eq_ignore_ascii_case("es") {
            Lang::Es
        } else {
            Lang::En
        }
    }
}

#[cfg(not(test))]
mod state {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ENGLISH: AtomicBool = AtomicBool::new(false);
    pub fn get() -> bool {
        ENGLISH.load(Ordering::Relaxed)
    }
    pub fn set(english: bool) {
        ENGLISH.store(english, Ordering::Relaxed);
    }
}

// Tests run in parallel, so each thread has its own language.
#[cfg(test)]
mod state {
    use std::cell::Cell;
    thread_local!(static ENGLISH: Cell<bool> = const { Cell::new(false) });
    pub fn get() -> bool {
        ENGLISH.get()
    }
    pub fn set(english: bool) {
        ENGLISH.set(english);
    }
}

pub fn is_english() -> bool {
    state::get()
}

pub fn current() -> Lang {
    if is_english() { Lang::En } else { Lang::Es }
}

pub fn set(lang: Lang) {
    state::set(lang == Lang::En);
}

/// `--lang`, then `SURCO_LANG`, then the saved choice, then the system language.
pub fn resolve(flag: Option<&str>) -> Result<Lang> {
    let env = std::env::var("SURCO_LANG").ok();
    for choice in [flag, env.as_deref()].into_iter().flatten() {
        if !choice.trim().is_empty() {
            return Lang::parse(choice);
        }
    }
    // A broken config file is reported later, by whatever needs the rest of it.
    if let Some(saved) = config::load_config().ok().and_then(|c| c.language) {
        return Lang::parse(&saved);
    }
    Ok(system_language())
}

fn system_language() -> Lang {
    for name in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        match std::env::var(name) {
            Ok(v) if !v.is_empty() && v != "C" && v != "POSIX" && !v.starts_with("C.") => {
                return Lang::from_locale(&v);
            }
            _ => {}
        }
    }
    // macOS apps often start without a locale in the environment.
    #[cfg(target_os = "macos")]
    if let Ok(out) = std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleLocale"])
        .output()
    {
        return Lang::from_locale(String::from_utf8_lossy(&out.stdout).trim());
    }
    Lang::En
}

/// Applies the language and remembers it for next time.
pub fn save(lang: Lang) -> Result<()> {
    let mut cfg = config::load_config()?;
    cfg.language = Some(lang.code().to_string());
    config::save_config(&cfg)?;
    set(lang);
    Ok(())
}

#[macro_export]
macro_rules! t {
    ($es:expr, $en:expr) => {
        if $crate::lang::is_english() { $en } else { $es }
    };
}

#[macro_export]
macro_rules! tf {
    ($es:literal, $en:literal $(, $($args:tt)*)?) => {
        if $crate::lang::is_english() {
            format!($en $(, $($args)*)?)
        } else {
            format!($es $(, $($args)*)?)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_and_choice_select_the_language() {
        for (locale, lang) in [
            ("es_ES.UTF-8", Lang::Es),
            ("es-MX", Lang::Es),
            ("es", Lang::Es),
            ("en_US.UTF-8", Lang::En),
            ("fr_FR", Lang::En),
            ("est_EE", Lang::En),
            ("", Lang::En),
        ] {
            assert_eq!(Lang::from_locale(locale), lang, "{locale}");
        }
        assert_eq!(Lang::parse(" EN ").unwrap(), Lang::En);
        assert!(Lang::parse("fr").is_err());
        assert_eq!(resolve(Some("en")).unwrap(), Lang::En);
    }

    #[test]
    fn macros_follow_the_language() {
        let n = 3;
        assert_eq!(tf!("{n} canciones de {}", "{n} songs by {}", "X"), "3 canciones de X");
        set(Lang::En);
        assert_eq!(tf!("{n} canciones de {}", "{n} songs by {}", "X"), "3 songs by X");
        assert_eq!(t!("sí", "yes"), "yes");
    }
}
