//! Bootstrap settings, from a TOML file and `DALSEGNO_*` environment variables (D-24).
//!
//! The environment wins, so a container can override a mounted file.

use crate::export::{Destination, PlexTarget};
use crate::zone::{DEFAULT_ZONE, parse_zone};
use chrono::NaiveTime;
use chrono_tz::Tz;
use dalsegno_core::redact::Redacted;
use dalsegno_io::transfer::Ownership;
use dalsegno_io::webhook::WebhookFormat;
use serde::Deserialize;
use std::env;
use std::fs;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

/// Loopback, as the service sits behind an authenticating proxy (D-20).
const DEFAULT_BIND: &str = "127.0.0.1:8737";
const CONFIG_ENV: &str = "DALSEGNO_CONFIG";
const DEFAULT_FILE: &str = ".config/dalsegno/config.toml";
/// How the time of the daily summary is written.
const SUMMARY_TIME_FORMAT: &str = "%H:%M";
/// What is said when the time of the daily summary cannot be read.
const BAD_SUMMARY_TIME: &str =
    "DALSEGNO_DAILY_SUMMARY is not a time such as 09:00, so the daily summary is off";

/// The host's or container's own zone, which has no `DALSEGNO_` prefix.
const ZONE_ENV: &str = "TZ";
/// What is said when `TZ` names no zone.
const BAD_ZONE: &str = "TZ is not a time zone such as Asia/Tokyo, so times are in UTC";

/// Why settings could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The file exists and cannot be read.
    #[error("cannot read the settings file {path}: {source}")]
    Read {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// The file is not valid. The parser's message is left out, as it quotes the line.
    #[error("the settings file {0} is not valid")]
    Parse(PathBuf),
    /// A required setting is missing.
    #[error("{0} is not set")]
    Missing(&'static str),
    /// A setting has the wrong form.
    #[error("{0} is not valid")]
    Invalid(&'static str),
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileSettings {
    data: Option<PathBuf>,
    library: Option<PathBuf>,
    bind: Option<String>,
    cookies: Option<PathBuf>,
    webhook: Option<String>,
    webhook_format: Option<String>,
    public_url: Option<String>,
    daily_summary: Option<String>,
    plex_url: Option<String>,
    plex_token: Option<String>,
    plex_section: Option<u32>,
    library_mode: Option<String>,
    library_owner: Option<String>,
}

/// The settings the service starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Fragments, database and work area.
    pub data: PathBuf,
    /// Library root.
    pub library: Option<PathBuf>,
    /// Address of the API.
    pub bind: SocketAddr,
    /// Cookie file for yt-dlp.
    pub cookies: Option<PathBuf>,
    /// Notification webhook, which can embed a secret.
    pub webhook: Option<Redacted<String>>,
    /// How the webhook wants its messages.
    pub webhook_format: WebhookFormat,
    /// Base of the links in notifications.
    pub public_url: Option<String>,
    /// When the daily summary goes out. None turns it off.
    pub daily_summary: Option<NaiveTime>,
    /// The time zone of every time shown, from `TZ`, or UTC.
    pub timezone: Tz,
    /// Optional settings that could not be read and were left off, in words. The service runs
    /// without them rather than stopping the recording.
    pub ignored: Vec<String>,
    /// Plex base URL.
    pub plex_url: Option<String>,
    /// Plex token.
    pub plex_token: Option<Redacted<String>>,
    /// Plex library section that exports land in.
    pub plex_section: Option<u32>,
    /// Mode of exported files in the library.
    pub library_mode: u32,
    /// Owner of exported files in the library, as uid and gid.
    pub library_owner: Option<(u32, u32)>,
}

/// Mode of exported files when none is set.
pub const DEFAULT_LIBRARY_MODE: u32 = 0o640;
const BAD_LIBRARY_MODE: &str =
    "DALSEGNO_LIBRARY_MODE is not an octal mode such as 640, so 640 is used";
const BAD_LIBRARY_OWNER: &str =
    "DALSEGNO_LIBRARY_OWNER is not uid:gid, so files keep the service's owner";
const BAD_PLEX_SECTION: &str = "DALSEGNO_PLEX_SECTION is not a number, so Plex is not asked";

/// Reads an octal file mode such as `640`.
pub fn parse_mode(text: &str) -> Option<u32> {
    u32::from_str_radix(text.trim(), 8)
        .ok()
        .filter(|mode| *mode <= 0o777)
}

/// Reads an owner given as `uid:gid`.
pub fn parse_owner(text: &str) -> Option<(u32, u32)> {
    let (user, group) = text.trim().split_once(':')?;
    Some((user.parse().ok()?, group.parse().ok()?))
}

/// Reads an optional value, noting a bad one in `ignored` and leaving it off.
fn optional<T>(
    text: Option<String>,
    parse: impl Fn(&str) -> Option<T>,
    problem: &str,
    ignored: &mut Vec<String>,
) -> Option<T> {
    let text = text?;
    let parsed = parse(&text);
    if parsed.is_none() {
        ignored.push(problem.to_string());
    }
    parsed
}

/// Reads a time such as `09:00`. Quotes around it are dropped, as a compose list item
/// (`- KEY="09:00"`) passes them on.
pub(crate) fn parse_summary_time(text: &str) -> Option<NaiveTime> {
    let unquoted = text
        .trim()
        .trim_matches(|character| character == '"' || character == '\'');
    NaiveTime::parse_from_str(unquoted.trim(), SUMMARY_TIME_FORMAT).ok()
}

fn read_file(path: &Path, is_required: bool) -> Result<FileSettings, ConfigError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound && !is_required => {
            return Ok(FileSettings::default());
        }
        Err(source) => {
            let path = path.to_path_buf();
            return Err(ConfigError::Read { path, source });
        }
    };
    toml::from_str(&text).map_err(|_| ConfigError::Parse(path.to_path_buf()))
}

impl Config {
    /// Reads the file, if there is one, and the environment of this process. A file named by
    /// `DALSEGNO_CONFIG` must exist.
    pub fn load() -> Result<Self, ConfigError> {
        let read = |name: &str| env::var(name).ok().filter(|value| !value.is_empty());
        let named = read(CONFIG_ENV).map(PathBuf::from);
        let is_required = named.is_some();
        let path = named.or_else(|| read("HOME").map(|home| Path::new(&home).join(DEFAULT_FILE)));
        let file = match path {
            Some(path) => read_file(&path, is_required)?,
            None => FileSettings::default(),
        };
        Self::merge(file, read)
    }

    fn merge(
        file: FileSettings,
        read: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, ConfigError> {
        let data = read("DALSEGNO_DATA").map(PathBuf::from).or(file.data);
        let bind = read("DALSEGNO_BIND")
            .or(file.bind)
            .unwrap_or_else(|| DEFAULT_BIND.to_string());
        let webhook_format = read("DALSEGNO_WEBHOOK_FORMAT")
            .or(file.webhook_format)
            .map_or(Some(WebhookFormat::Slack), |text| {
                WebhookFormat::parse(&text)
            })
            .ok_or(ConfigError::Invalid("DALSEGNO_WEBHOOK_FORMAT"))?;
        let daily_summary = read("DALSEGNO_DAILY_SUMMARY")
            .or(file.daily_summary)
            .map(|text| parse_summary_time(&text));
        let mut ignored = match daily_summary {
            Some(None) => vec![BAD_SUMMARY_TIME.to_string()],
            _ => Vec::new(),
        };
        let timezone = optional(read(ZONE_ENV), parse_zone, BAD_ZONE, &mut ignored);
        let plex_section = optional(
            read("DALSEGNO_PLEX_SECTION").or(file.plex_section.map(|section| section.to_string())),
            |text| text.trim().parse().ok(),
            BAD_PLEX_SECTION,
            &mut ignored,
        );
        let library_mode = optional(
            read("DALSEGNO_LIBRARY_MODE").or(file.library_mode),
            parse_mode,
            BAD_LIBRARY_MODE,
            &mut ignored,
        );
        let library_owner = optional(
            read("DALSEGNO_LIBRARY_OWNER").or(file.library_owner),
            parse_owner,
            BAD_LIBRARY_OWNER,
            &mut ignored,
        );
        Ok(Self {
            data: data.ok_or(ConfigError::Missing("DALSEGNO_DATA"))?,
            library: read("DALSEGNO_LIBRARY").map(PathBuf::from).or(file.library),
            bind: bind
                .parse()
                .map_err(|_| ConfigError::Invalid("DALSEGNO_BIND"))?,
            cookies: read("DALSEGNO_COOKIES").map(PathBuf::from).or(file.cookies),
            webhook: read("DALSEGNO_WEBHOOK").or(file.webhook).map(Redacted::new),
            webhook_format,
            public_url: read("DALSEGNO_PUBLIC_URL").or(file.public_url),
            daily_summary: daily_summary.flatten(),
            timezone: timezone.unwrap_or(DEFAULT_ZONE),
            ignored,
            plex_url: read("DALSEGNO_PLEX_URL").or(file.plex_url),
            plex_token: read("DALSEGNO_PLEX_TOKEN")
                .or(file.plex_token)
                .map(Redacted::new),
            plex_section,
            library_mode: library_mode.unwrap_or(DEFAULT_LIBRARY_MODE),
            library_owner,
        })
    }
}

impl Config {
    /// Where exports go: the library with its owner and mode, and Plex when its URL, token and
    /// section are all set. None without a library.
    pub fn destination(&self) -> Option<Destination> {
        let plex = match (&self.plex_url, &self.plex_token, self.plex_section) {
            (Some(url), Some(token), Some(section)) => Some(PlexTarget {
                url: url.clone(),
                token: token.clone(),
                section,
            }),
            _ => None,
        };
        Some(Destination {
            library_root: self.library.clone()?,
            ownership: Ownership {
                mode: self.library_mode,
                owner: self.library_owner,
            },
            plex,
        })
    }

    /// What the settings screen shows of the bootstrap values (D-24). Secrets and the cookie
    /// file show only whether they are set.
    pub fn bootstrap_view(&self) -> serde_json::Value {
        let path = |path: &Path| path.display().to_string();
        let format = match self.webhook_format {
            WebhookFormat::Slack => "slack",
            WebhookFormat::Mattermost => "mattermost",
            WebhookFormat::Ntfy => "ntfy",
        };
        serde_json::json!({
            "data": path(&self.data),
            "library": self.library.as_deref().map(path),
            "bind": self.bind.to_string(),
            "cookies": self.cookies.is_some(),
            "webhook": self.webhook.is_some(),
            "webhook_format": format,
            "public_url": self.public_url,
            "plex_url": self.plex_url,
            "plex_token": self.plex_token.is_some(),
            "plex_section": self.plex_section,
            "library_mode": format!("{:o}", self.library_mode),
            "library_owner": self.library_owner.map(|(user, group)| format!("{user}:{group}")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn exports_go_to_the_library_and_to_plex_only_when_it_is_fully_set() {
        let none = Config::merge(file("data = \"/d\""), no_environment).unwrap();
        let library = Config::merge(
            file("data = \"/d\"\nlibrary = \"/l\"\nplex_url = \"http://plex.invalid\""),
            no_environment,
        )
        .unwrap();
        let plex = Config::merge(
            file(
                "data = \"/d\"\nlibrary = \"/l\"\nplex_url = \"http://plex.invalid\"\n\
                 plex_token = \"t\"\nplex_section = 3",
            ),
            no_environment,
        )
        .unwrap();

        assert!(none.destination().is_none());
        let partial = library.destination().unwrap();
        assert_eq!(partial.library_root, PathBuf::from("/l"));
        assert_eq!(partial.ownership.mode, 0o640);
        assert!(partial.plex.is_none());
        assert_eq!(plex.destination().unwrap().plex.unwrap().section, 3);
    }

    fn no_environment(_: &str) -> Option<String> {
        None
    }

    fn file(text: &str) -> FileSettings {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn the_file_gives_the_settings() {
        let config = Config::merge(
            file("data = \"/data\"\nlibrary = \"/library\"\nbind = \"0.0.0.0:9000\""),
            no_environment,
        )
        .unwrap();

        assert_eq!(config.data, PathBuf::from("/data"));
        assert_eq!(config.library, Some(PathBuf::from("/library")));
        assert_eq!(config.bind.port(), 9000);
    }

    #[test]
    fn the_bootstrap_view_says_whether_a_secret_is_set_and_never_shows_it() {
        let secret = "https://hooks.example/T000/B000/XXXX";
        let environment = |name: &str| (name == "DALSEGNO_WEBHOOK").then(|| secret.to_string());
        let config = Config::merge(file("data = \"/data\""), environment).unwrap();

        let view = config.bootstrap_view();

        assert_eq!(view["data"], "/data");
        assert_eq!(view["webhook"], true);
        assert_eq!(view["plex_token"], false);
        assert_eq!(view["webhook_format"], "slack");
        assert!(!view.to_string().contains(secret));
    }

    #[test]
    fn the_service_stays_on_loopback_unless_told() {
        let config = Config::merge(file("data = \"/data\""), no_environment).unwrap();

        assert!(config.bind.ip().is_loopback());
    }

    #[test]
    fn the_environment_wins() {
        let environment = |name: &str| (name == "DALSEGNO_DATA").then(|| "/other".to_string());

        let config = Config::merge(file("data = \"/data\""), environment).unwrap();

        assert_eq!(config.data, PathBuf::from("/other"));
    }

    #[test]
    fn the_data_directory_is_required() {
        let error = Config::merge(FileSettings::default(), no_environment).unwrap_err();

        assert!(matches!(error, ConfigError::Missing("DALSEGNO_DATA")));
    }

    #[test]
    fn a_bad_address_is_refused() {
        let error =
            Config::merge(file("data = \"/d\"\nbind = \"nowhere\""), no_environment).unwrap_err();

        assert!(matches!(error, ConfigError::Invalid("DALSEGNO_BIND")));
    }

    #[test]
    fn secrets_stay_out_of_debug_output() {
        let config = Config::merge(
            file("data = \"/d\"\nplex_token = \"sesame\"\nwebhook = \"https://x.invalid/sesame\""),
            no_environment,
        )
        .unwrap();

        assert!(!format!("{config:?}").contains("sesame"));
    }

    #[test]
    fn a_webhook_format_is_read_and_checked() {
        let config = Config::merge(
            file("data = \"/d\"\nwebhook_format = \"ntfy\""),
            no_environment,
        );
        assert_eq!(config.unwrap().webhook_format, WebhookFormat::Ntfy);

        let error = Config::merge(
            file("data = \"/d\"\nwebhook_format = \"x\""),
            no_environment,
        )
        .unwrap_err();
        assert!(matches!(error, ConfigError::Invalid(_)));
    }

    #[test]
    fn the_library_mode_defaults_to_640_and_owner_and_section_to_none() {
        let config = Config::merge(file("data = \"/d\""), no_environment).unwrap();

        assert_eq!(
            (
                config.library_mode,
                config.library_owner,
                config.plex_section
            ),
            (0o640, None, None)
        );
    }

    #[test]
    fn library_and_plex_settings_are_read_from_the_file_and_the_environment() {
        let environment = |name: &str| match name {
            "DALSEGNO_LIBRARY_MODE" => Some("664".to_string()),
            "DALSEGNO_PLEX_SECTION" => Some("4".to_string()),
            _ => None,
        };

        let config = Config::merge(
            file("data = \"/d\"\nlibrary_mode = \"600\"\nlibrary_owner = \"1000:100\"\nplex_section = 2"),
            environment,
        )
        .unwrap();

        assert_eq!(
            (
                config.library_mode,
                config.library_owner,
                config.plex_section
            ),
            (0o664, Some((1000, 100)), Some(4))
        );
        assert_eq!(config.bootstrap_view()["library_mode"], "664");
        assert_eq!(config.bootstrap_view()["library_owner"], "1000:100");
    }

    #[test]
    fn bad_library_and_plex_settings_are_left_off_without_stopping() {
        let environment = |name: &str| match name {
            "DALSEGNO_LIBRARY_MODE" => Some("rw-r".to_string()),
            "DALSEGNO_LIBRARY_OWNER" => Some("root".to_string()),
            "DALSEGNO_PLEX_SECTION" => Some("music".to_string()),
            _ => None,
        };

        let config = Config::merge(file("data = \"/d\""), environment).unwrap();

        assert_eq!(
            (
                config.library_mode,
                config.library_owner,
                config.plex_section
            ),
            (0o640, None, None)
        );
        assert_eq!(
            config.ignored,
            [BAD_PLEX_SECTION, BAD_LIBRARY_MODE, BAD_LIBRARY_OWNER]
        );
    }

    #[test]
    fn modes_and_owners_are_parsed_strictly() {
        assert_eq!(parse_mode("640"), Some(0o640));
        assert_eq!(parse_mode("1777"), None);
        assert_eq!(parse_mode("9"), None);
        assert_eq!(parse_owner("1000:100"), Some((1000, 100)));
        assert_eq!(parse_owner("1000"), None);
        assert_eq!(parse_owner("a:b"), None);
    }

    #[test]
    fn the_daily_summary_is_off_unless_a_time_is_given() {
        let off = Config::merge(file("data = \"/d\""), no_environment).unwrap();
        let on = Config::merge(
            file("data = \"/d\"\ndaily_summary = \"09:30\""),
            no_environment,
        )
        .unwrap();

        assert_eq!(off.daily_summary, None);
        assert_eq!(on.daily_summary, NaiveTime::from_hms_opt(9, 30, 0));
    }

    #[test]
    fn the_environment_sets_the_summary_time() {
        let environment =
            |name: &str| (name == "DALSEGNO_DAILY_SUMMARY").then(|| "21:05".to_string());

        let config = Config::merge(
            file("data = \"/d\"\ndaily_summary = \"09:30\""),
            environment,
        )
        .unwrap();

        assert_eq!(config.daily_summary, NaiveTime::from_hms_opt(21, 5, 0));
    }

    #[test]
    fn quotes_around_the_summary_time_are_dropped() {
        let environment =
            |name: &str| (name == "DALSEGNO_DAILY_SUMMARY").then(|| " \"06:00\" ".to_string());

        let config = Config::merge(file("data = \"/d\""), environment).unwrap();

        assert_eq!(config.daily_summary, NaiveTime::from_hms_opt(6, 0, 0));
        assert!(config.ignored.is_empty());
    }

    #[test]
    fn a_bad_summary_time_turns_the_summary_off_without_stopping() {
        let config = Config::merge(
            file("data = \"/d\"\ndaily_summary = \"9 am\""),
            no_environment,
        )
        .unwrap();

        assert_eq!(config.daily_summary, None);
        assert_eq!(config.ignored, [BAD_SUMMARY_TIME]);
    }

    #[test]
    fn the_time_zone_comes_from_tz_and_is_utc_without_it() {
        let with = |zone: &'static str| {
            Config::merge(file("data = \"/d\""), move |name: &str| {
                (name == "TZ").then(|| zone.to_string())
            })
            .unwrap()
        };
        let unset = Config::merge(file("data = \"/d\""), no_environment).unwrap();

        assert_eq!(unset.timezone, Tz::UTC);
        assert!(unset.ignored.is_empty());
        assert_eq!(with("Asia/Tokyo").timezone, Tz::Asia__Tokyo);
        assert_eq!(with("JST-9").timezone, Tz::UTC);
        assert_eq!(with("JST-9").ignored, [BAD_ZONE]);
    }

    #[test]
    fn an_unknown_key_is_refused() {
        assert!(toml::from_str::<FileSettings>("dat = \"/d\"").is_err());
    }

    #[test]
    fn a_default_file_may_be_missing() {
        let root = tempdir().unwrap();

        assert!(read_file(&root.path().join("none.toml"), false).is_ok());
    }

    #[test]
    fn a_named_file_must_exist() {
        let root = tempdir().unwrap();

        let error = read_file(&root.path().join("none.toml"), true).unwrap_err();

        assert!(matches!(error, ConfigError::Read { .. }));
    }

    #[test]
    fn a_broken_file_does_not_echo_its_contents() {
        let root = tempdir().unwrap();
        let path = root.path().join("config.toml");
        fs::write(&path, "plex_token = sesame").unwrap();

        let error = read_file(&path, false).unwrap_err();

        assert!(!error.to_string().contains("sesame"));
    }
}
