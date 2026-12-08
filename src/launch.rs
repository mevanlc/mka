use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::{self, Path};
use std::process::{Child, Command};

use crate::cli::Cli;

const EDITOR_VARIABLES: &[&str] = &["MKA_EDITOR", "VISUAL", "EDITOR"];
const OPEN_VARIABLES: &[&str] = &["MKA_OPEN"];

const EDITORS: &[(&str, &[&str])] = if cfg!(windows) {
    &[("notepad.exe", &[])]
} else {
    &[("nvim", &[]), ("vim", &[]), ("vi", &[])]
};

const OPENERS: &[(&str, &[&str])] = if cfg!(windows) {
    &[("explorer.exe", &[])]
} else if cfg!(target_os = "macos") {
    &[("open", &[])]
} else if cfg!(target_os = "linux") {
    &[("xdg-open", &[]), ("gio", &["open"])]
} else {
    &[]
};

pub(crate) fn run(cli: &Cli, target: &Path) {
    let edit = cli.edit && !target.is_dir();
    if !edit && !cli.open {
        return;
    }

    // Absolute paths keep names such as -draft and +notes from becoming options.
    let path = match path::absolute(target) {
        Ok(path) => path,
        Err(error) => {
            report(format_args!(
                "cannot resolve launch target {target:?}: {error}"
            ));
            return;
        }
    };
    let path = path.as_path();
    #[cfg(windows)]
    let path = dunce::simplified(path);

    if edit && let Err(error) = launch(path, EDITOR_VARIABLES, EDITORS) {
        report(format_args!("cannot edit {target:?}: {error}"));
    }
    if cli.open
        && let Err(error) = launch(path, OPEN_VARIABLES, OPENERS)
    {
        report(format_args!("cannot open {target:?}: {error}"));
    }
}

fn launch(path: &Path, variables: &[&str], defaults: &[(&str, &[&str])]) -> Result<(), String> {
    if let Some((variable, mut command)) = configured_command(variables)? {
        let mut child = command.arg(path).spawn().map_err(|error| {
            format!(
                "cannot start {:?} from {variable}: {error}",
                command.get_program()
            )
        })?;
        return wait(&mut child, command.get_program());
    }

    let setting = variables[0];
    if defaults.is_empty() {
        return Err(format!(
            "set {setting} to choose an opener on this platform"
        ));
    }

    let mut errors = Vec::new();
    for &(program, args) in defaults {
        match Command::new(program).args(args).arg(path).spawn() {
            // Explorer can hand off the request to an existing shell process.
            Ok(_) if cfg!(windows) && program == "explorer.exe" => return Ok(()),
            Ok(mut child) => return wait(&mut child, OsStr::new(program)),
            Err(error) => errors.push(format!("{program}: {error}")),
        }
    }
    Err(format!(
        "could not start any default command ({}). Set {setting} to choose one",
        errors.join("; ")
    ))
}

fn configured_command<'a>(variables: &[&'a str]) -> Result<Option<(&'a str, Command)>, String> {
    for &variable in variables {
        let Some(value) = env::var_os(variable) else {
            continue;
        };
        let mut words = command_words(&value)
            .ok_or_else(|| format!("could not parse the command in {variable}"))?;
        let Some(program) = words.next() else {
            continue;
        };
        if program.is_empty() {
            return Err(format!("{variable} names an empty executable"));
        }
        let mut command = Command::new(program);
        command.args(words);
        return Ok(Some((variable, command)));
    }
    Ok(None)
}

#[cfg(unix)]
fn command_words(value: &OsStr) -> Option<impl Iterator<Item = OsString>> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    Some(
        shlex::bytes::split(value.as_bytes())?
            .into_iter()
            .map(OsString::from_vec),
    )
}

#[cfg(windows)]
fn command_words(value: &OsStr) -> Option<impl Iterator<Item = OsString>> {
    Some(windows_args::ArgsOs::parse_args(value))
}

fn wait(child: &mut Child, program: &OsStr) -> Result<(), String> {
    let status = child
        .wait()
        .map_err(|error| format!("cannot wait for {program:?}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program:?} exited with {status}"))
    }
}

fn report(message: std::fmt::Arguments<'_>) {
    let _ = writeln!(io::stderr().lock(), "mka: {message}");
}
