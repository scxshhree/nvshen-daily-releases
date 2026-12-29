use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
};

pub(crate) const FLAG: &str = "--daily-cli";
pub(crate) const USAGE: &str = "\
--daily-cli list\n\
--daily-cli plan --id UUID [--id UUID ...] --task KEY [--task KEY ...] [--concurrency 1..12]\n\
--daily-cli run  --id UUID [--id UUID ...] --task KEY [--task KEY ...] [--concurrency 1..12]\n\
--daily-cli help\n";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Help,
    List,
    Plan(Selection),
    Run(Selection),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) ids: Vec<String>,
    pub(crate) keys: Vec<String>,
    pub(crate) concurrency: usize,
}

/// Args after the executable name. Other startup modes remain untouched.
pub(crate) fn parse(
    args: impl IntoIterator<Item = OsString>,
) -> Option<Result<Command, &'static str>> {
    let mut args = args.into_iter();
    if args.next().as_deref() != Some(OsStr::new(FLAG)) {
        return None;
    }
    Some(parse_command(args))
}

fn parse_command(mut args: impl Iterator<Item = OsString>) -> Result<Command, &'static str> {
    let command = args.next();
    let run = match command.as_deref().and_then(OsStr::to_str) {
        Some("help" | "--help") if args.next().is_none() => return Ok(Command::Help),
        Some("list") if args.next().is_none() => return Ok(Command::List),
        Some("plan") => false,
        Some("run") => true,
        _ => return Err("expected a daily-cli command; use --daily-cli help"),
    };
    let mut ids = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut keys = Vec::new();
    let mut seen_keys = HashSet::new();
    let mut concurrency = None;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--id") => {
                let id = next_value(&mut args)?;
                let parsed = uuid::Uuid::parse_str(&id).map_err(|_| "invalid saved account ID")?;
                if id != parsed.to_string() || ids.len() >= 1000 || !seen_ids.insert(parsed) {
                    return Err("use distinct canonical saved account IDs (up to 1000)");
                }
                ids.push(id);
            }
            Some("--task") => {
                let task = next_value(&mut args)?;
                if task.is_empty()
                    || task.len() > 64
                    || !task.bytes().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_')
                    })
                    || !seen_keys.insert(task.clone())
                {
                    return Err("use distinct task keys");
                }
                keys.push(task);
            }
            Some("--concurrency") if concurrency.is_none() => {
                let value = next_value(&mut args)?;
                concurrency = Some(
                    value
                        .parse::<usize>()
                        .ok()
                        .filter(|n| (1..=12).contains(n))
                        .ok_or("concurrency must be between 1 and 12")?,
                );
            }
            _ => return Err("unknown or repeated daily-cli option"),
        }
    }
    if ids.is_empty() || keys.is_empty() {
        return Err("select at least one saved account ID and one task key");
    }
    let selection = Selection {
        ids,
        keys,
        concurrency: concurrency.unwrap_or(1),
    };
    Ok(if run {
        Command::Run(selection)
    } else {
        Command::Plan(selection)
    })
}

fn next_value(args: &mut impl Iterator<Item = OsString>) -> Result<String, &'static str> {
    args.next()
        .and_then(|s| s.into_string().ok())
        .ok_or("missing or invalid daily-cli option value")
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "00000000-0000-4000-8000-000000000001";
    const B: &str = "00000000-0000-4000-8000-000000000002";

    fn args(values: &[&str]) -> Option<Result<Command, &'static str>> {
        parse(values.iter().map(OsString::from))
    }

    #[test]
    fn only_the_daily_flag_owns_a_command() {
        assert_eq!(args(&["--tauri-release-selfcheck", FLAG]), None);
        assert_eq!(args(&[FLAG, "list"]), Some(Ok(Command::List)));
        assert_eq!(args(&[FLAG, "help"]), Some(Ok(Command::Help)));
        assert!(args(&[FLAG, "list", "extra"]).unwrap().is_err());
    }

    #[test]
    fn explicit_selection_preserves_order_and_plan_does_not_become_run() {
        assert_eq!(
            args(&[
                FLAG,
                "plan",
                "--id",
                B,
                "--task",
                "7day",
                "--id",
                A,
                "--task",
                "mail",
                "--concurrency",
                "12"
            ]),
            Some(Ok(Command::Plan(Selection {
                ids: vec![B.into(), A.into()],
                keys: vec!["7day".into(), "mail".into()],
                concurrency: 12,
            })))
        );
        let result = args(&[FLAG, "run", "--id", A, "--task", "mail"]);
        assert!(matches!(
            result,
            Some(Ok(Command::Run(Selection { concurrency: 1, .. })))
        ));
    }

    #[test]
    fn invalid_scope_is_rejected_without_echoing_arguments() {
        for extra in [
            vec!["--id", A],
            vec!["--task", "mail"],
            vec!["--concurrency", "13"],
            vec!["--concurrency", "0"],
            vec!["--password", "do-not-echo"],
            vec!["--task", "api://bad"],
        ] {
            let mut input = vec![FLAG, "run", "--id", A, "--task", "mail"];
            input.extend(extra);
            let error = args(&input).unwrap().unwrap_err();
            assert!(!error.contains("do-not-echo"));
        }
        assert!(args(&[FLAG, "run", "--task", "mail"]).unwrap().is_err());
        assert!(args(&[FLAG, "run", "--id", A]).unwrap().is_err());
    }
}
