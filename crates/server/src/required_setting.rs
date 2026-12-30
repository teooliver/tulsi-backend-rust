//! Settings the server can't run safely without (TUL-057).
//!
//! In a debug build (`cargo run`) a missing one falls back to a default for
//! local development. A release build, which is what the Dockerfile makes and
//! production runs, refuses to start instead.

/// Whether this build may use the local development defaults.
pub const DEV_DEFAULTS_ALLOWED: bool = cfg!(debug_assertions);

pub const DATABASE_URL: RequiredSetting = RequiredSetting {
    name: "DATABASE_URL",
    // The docker compose Postgres over TLS, verified against the dev CA in
    // .dev-certs/ (see docker-compose.yml), like Neon in production.
    dev_default: concat!(
        "postgres://db_user_test:12345@localhost:5432/tulsi_test_db",
        "?sslmode=verify-full&sslrootcert=",
        env!("CARGO_MANIFEST_DIR"),
        "/../../.dev-certs/ca.crt"
    ),
};

pub const JWT_SECRET: RequiredSetting = RequiredSetting {
    name: "JWT_SECRET",
    dev_default: api::DEV_JWT_SECRET,
};

pub struct RequiredSetting {
    name: &'static str,
    dev_default: &'static str,
}

impl RequiredSetting {
    /// Reads the setting from the environment. The error says what to fix and
    /// never contains the value, so it's safe to log.
    pub fn read(&self) -> Result<String, String> {
        self.resolve(std::env::var(self.name).ok(), DEV_DEFAULTS_ALLOWED)
    }

    /// An empty value counts as missing. Without dev defaults, setting the
    /// variable to the default itself is refused too: it's public in this repo.
    fn resolve(&self, value: Option<String>, dev_defaults_allowed: bool) -> Result<String, String> {
        let name = self.name;
        match value.filter(|v| !v.trim().is_empty()) {
            Some(value) if value == self.dev_default && !dev_defaults_allowed => Err(format!(
                "{name} is set to the public development default. Set it to a private value."
            )),
            Some(value) => Ok(value),
            None if dev_defaults_allowed => Ok(self.dev_default.to_string()),
            None => Err(format!(
                "{name} is not set (or is empty). A release build has no default for it."
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: [RequiredSetting; 2] = [DATABASE_URL, JWT_SECRET];

    #[test]
    fn release_build_refuses_a_missing_or_empty_setting() {
        for setting in SETTINGS {
            for value in [None, Some(""), Some("  ")] {
                let error = setting.resolve(value.map(String::from), false).unwrap_err();
                assert!(error.contains(setting.name), "{error}");
            }
        }
    }

    #[test]
    fn release_build_refuses_the_dev_default_without_printing_it() {
        for setting in SETTINGS {
            let error = setting
                .resolve(Some(setting.dev_default.to_string()), false)
                .unwrap_err();
            assert!(error.contains(setting.name), "{error}");
            assert!(!error.contains(setting.dev_default), "{error}");
        }
    }

    #[test]
    fn debug_build_falls_back_to_the_dev_default() {
        for setting in SETTINGS {
            for value in [None, Some("")] {
                let resolved = setting.resolve(value.map(String::from), true);
                assert_eq!(resolved.as_deref(), Ok(setting.dev_default));
            }
        }
    }

    #[test]
    fn both_builds_use_a_private_value_as_given() {
        for setting in SETTINGS {
            for dev_defaults_allowed in [true, false] {
                let resolved = setting.resolve(Some("private".to_string()), dev_defaults_allowed);
                assert_eq!(resolved.as_deref(), Ok("private"));
            }
        }
    }
}
