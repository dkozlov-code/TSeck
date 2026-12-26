use std::fmt;

/// What the binary should do after parsing command-line arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Open the desktop application.
    Run,
    /// Print the version and exit.
    Version,
    /// Print usage information and exit.
    Help,
}

/// Error returned for an unrecognised command-line argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError {
    argument: String,
}

impl CliError {
    pub fn argument(&self) -> &str {
        &self.argument
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown argument: {}", self.argument)
    }
}

impl std::error::Error for CliError {}

/// Parse command-line arguments (without the executable name).
///
/// The GUI is the default action: running `tseck` without arguments opens the
/// dashboard. `--version` and `--help` make the binary smoke-testable in
/// headless environments such as Docker and CI.
pub fn parse_args<I, S>(args: I) -> Result<Action, CliError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut action = None;

    for argument in args {
        let argument = argument.as_ref();
        let next = match argument {
            "-h" | "--help" => Action::Help,
            "-V" | "--version" => Action::Version,
            other => {
                return Err(CliError {
                    argument: other.to_string(),
                });
            }
        };

        if let Some(previous) = action
            && previous != next
        {
            return Err(CliError {
                argument: argument.to_string(),
            });
        }
        action = Some(next);
    }

    Ok(action.unwrap_or(Action::Run))
}

/// Usage text for `tseck --help`.
pub fn help() -> String {
    format!(
        "{name} {version}\n\
         Локальный аудитор технических заданий.\n\
         \n\
         Использование:\n\
         \x20 tseck                 открыть приложение\n\
         \n\
         Опции:\n\
         \x20 -h, --help            показать эту справку\n\
         \x20 -V, --version         показать версию\n",
        name = crate::APP_NAME,
        version = crate::VERSION,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_arguments_opens_the_app() {
        assert_eq!(parse_args([] as [&str; 0]), Ok(Action::Run));
    }

    #[test]
    fn version_flags_are_recognised() {
        for flag in ["-V", "--version"] {
            assert_eq!(parse_args([flag]), Ok(Action::Version));
        }
    }

    #[test]
    fn help_flags_are_recognised() {
        for flag in ["-h", "--help"] {
            assert_eq!(parse_args([flag]), Ok(Action::Help));
        }
    }

    #[test]
    fn duplicate_flags_are_accepted() {
        assert_eq!(parse_args(["--version", "--version"]), Ok(Action::Version));
    }

    #[test]
    fn unknown_arguments_are_rejected() {
        let error = parse_args(["--unknown"]).expect_err("unknown flag must be rejected");
        assert_eq!(error.argument(), "--unknown");
        assert_eq!(error.to_string(), "unknown argument: --unknown");
    }

    #[test]
    fn conflicting_flags_are_rejected() {
        assert!(parse_args(["--version", "--help"]).is_err());
    }

    #[test]
    fn help_contains_product_name_and_version() {
        let help = help();
        assert!(help.contains(crate::APP_NAME));
        assert!(help.contains(crate::VERSION));
        assert!(help.contains("--version"));
    }
}
