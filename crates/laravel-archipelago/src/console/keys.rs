use std::path::Path;

use laravel::console::{Console, command};

use crate::rpc::auth::generate;

const SIGN_KEY: &str = "RPC_SIGN_KEY";

/// Generate the key this service signs its calls with, as `key:generate` does for APP_KEY.
#[command("rpc:keys")]
pub async fn rpc_keys(
    /// Print the keys without changing `.env`; the sign key then shows in the terminal.
    #[arg(long)]
    show: bool,
    /// Replace an RPC_SIGN_KEY `.env` already has: the services this one calls refuse it until they get the new
    /// verifying key.
    #[arg(long)]
    force: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let (sign, verify) = generate();
    if show {
        console.line(format!("{SIGN_KEY}={sign}"));
    } else {
        let env = Path::new(".env");
        let template = if env.exists() { env } else { Path::new(".env.example") };
        let contents = match with_sign_key(&std::fs::read_to_string(template)?, &sign, force) {
            Ok(contents) => contents,
            Err(error) => {
                console.error(error);
                return Ok(1);
            }
        };
        std::fs::write(env, contents)?;
        console.success(format!("{SIGN_KEY} set."));
    }
    console.line(format!(
        "This service's verifying key, for the services it calls: {verify}"
    ));

    Ok(0)
}

// the .env with RPC_SIGN_KEY set to `key`: an empty RPC_SIGN_KEY is filled, a set one only with `force`
fn with_sign_key(contents: &str, key: &str, force: bool) -> Result<String, String> {
    let prefix = format!("{SIGN_KEY}=");
    let line = format!("{prefix}{key}");
    let mut found = false;
    let mut lines = Vec::new();
    for current in contents.lines() {
        if let Some(value) = current.strip_prefix(&prefix) {
            if found {
                return Err(format!("{SIGN_KEY} appears twice in .env"));
            }
            if !value.is_empty() && !force {
                return Err(format!("{SIGN_KEY} is already set: use --force to replace it"));
            }
            found = true;
            lines.push(line.clone());
        } else {
            lines.push(current.to_owned());
        }
    }
    if !found {
        lines.push(line);
    }

    Ok(format!("{}\n", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::with_sign_key;

    #[test]
    fn an_empty_or_missing_sign_key_is_filled() {
        assert_eq!(
            with_sign_key("SERVICE_NAME=analytics\nRPC_SIGN_KEY=\n", "ab", false).unwrap(),
            "SERVICE_NAME=analytics\nRPC_SIGN_KEY=ab\n"
        );
        assert_eq!(
            with_sign_key("SERVICE_NAME=analytics\n", "ab", false).unwrap(),
            "SERVICE_NAME=analytics\nRPC_SIGN_KEY=ab\n"
        );
    }

    #[test]
    fn a_set_sign_key_is_replaced_only_with_force() {
        assert!(with_sign_key("RPC_SIGN_KEY=cd\n", "ab", false).is_err());
        assert_eq!(
            with_sign_key("RPC_SIGN_KEY=cd\n", "ab", true).unwrap(),
            "RPC_SIGN_KEY=ab\n"
        );
        assert!(with_sign_key("RPC_SIGN_KEY=\nRPC_SIGN_KEY=\n", "ab", true).is_err());
    }
}
