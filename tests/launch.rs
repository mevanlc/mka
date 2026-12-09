use std::fs;
use std::path::Path;
use std::process::Command;

fn mka(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mka"));
    command.current_dir(root);
    for variable in ["MKA_EDITOR", "VISUAL", "EDITOR", "MKA_OPEN"] {
        command.env_remove(variable);
    }
    command
}

#[test]
fn missing_launchers_do_not_change_filesystem_status() {
    let root = tempfile::tempdir().unwrap();
    let missing = format!("\"{}\"", root.path().join("missing-launcher").display());
    let mut command = mka(root.path());
    command
        .args(["-eo", "file"])
        .env("MKA_EDITOR", &missing)
        .env("MKA_OPEN", &missing);
    let output = command.output().unwrap();
    assert!(output.status.success());
    assert!(root.path().join("file").is_file());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("cannot edit \"file\""), "{stderr}");
    assert!(stderr.contains("cannot open \"file\""), "{stderr}");
    assert!(stderr.contains("missing-launcher"), "{stderr}");

    let output = mka(root.path())
        .args(["-eo", "--no-exist-ok", "file"])
        .env("MKA_EDITOR", &missing)
        .env("MKA_OPEN", &missing)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!stderr.contains("missing-launcher"), "{stderr}");
}

#[cfg(windows)]
#[test]
fn windows_override_accepts_a_quoted_executable_path() {
    let root = tempfile::tempdir().unwrap();
    let launcher = root.path().join("test launcher.exe");
    fs::copy(env!("CARGO_BIN_EXE_mka"), &launcher).unwrap();
    let output = mka(root.path())
        .args(["-o", "test file"])
        .env("MKA_OPEN", format!("\"{}\" --version", launcher.display()))
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
    assert!(output.stdout.starts_with(b"mka "));
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Output;

    fn stub(root: &Path, name: &str) {
        let path = root.join(name);
        fs::write(
            &path,
            r#"#!/bin/sh
            for target do :; done
            [ -e "$target" ] || exit 97
            command -p printf '%s\n' "${0##*/}" "$@"
            "#,
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn stdout(output: Output) -> String {
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn editor_precedence_and_fallbacks_preserve_literal_arguments() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        for name in ["custom editor", "visual", "editor", "vi"] {
            stub(&path, name);
        }
        let mut command = mka(&path);
        command
            .args(["--edit", "--", "-draft $HOME@@"])
            .env("PATH", &path)
            .env("MKA_EDITOR", "'custom editor' 'two words'")
            .env("VISUAL", "visual")
            .env("EDITOR", "editor");
        let file = path.join("-draft $HOME@");
        assert_eq!(
            stdout(command.output().unwrap()),
            format!("custom editor\ntwo words\n{}\n", file.display())
        );

        command.env("MKA_EDITOR", "");
        assert_eq!(
            stdout(command.output().unwrap()),
            format!("visual\n{}\n", file.display())
        );
        command.env_remove("VISUAL");
        assert_eq!(
            stdout(command.output().unwrap()),
            format!("editor\n{}\n", file.display())
        );
        command.env_remove("EDITOR");
        for name in ["vi", "vim", "nvim"] {
            stub(&path, name);
            assert_eq!(
                stdout(command.output().unwrap()),
                format!("{name}\n{}\n", file.display())
            );
        }
    }

    #[test]
    fn opens_explicit_paths_and_edits_only_non_directories() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        stub(&path, "editor");
        stub(&path, "opener");
        let mut command = mka(&path);
        command
            .env("PATH", &path)
            .env("MKA_EDITOR", "editor")
            .env("MKA_OPEN", "opener");

        let output = stdout(
            command
                .args(["-eo", "parent/dir/", "parent/file"])
                .output()
                .unwrap(),
        );
        let parent = path.join("parent");
        assert_eq!(
            output,
            format!(
                "opener\n{0}/dir\neditor\n{0}/file\nopener\n{0}/file\n",
                parent.display()
            )
        );

        let output = stdout(
            mka(&path)
                .env("PATH", &path)
                .env("MKA_EDITOR", "editor")
                .env("MKA_OPEN", "opener")
                .args(["-eo", "parent/dir@", "alias@@"])
                .output()
                .unwrap(),
        );
        assert_eq!(
            output,
            format!("opener\n{}\n", path.join("alias@").display())
        );
    }

    #[test]
    fn launcher_exit_failure_is_reported_with_its_status() {
        let root = tempfile::tempdir().unwrap();
        let output = mka(root.path())
            .args(["-o", "file"])
            .env("MKA_OPEN", "/bin/sh -c 'exit 7'")
            .output()
            .unwrap();
        assert!(output.status.success());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("exit status: 7"), "{stderr}");
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn moves_launch_at_the_final_path() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        stub(&path, "editor");
        fs::write(path.join("file"), b"contents").unwrap();
        let output = stdout(
            mka(&path)
                .args(["-me", "file", "new/"])
                .env("PATH", &path)
                .env("MKA_EDITOR", "editor")
                .output()
                .unwrap(),
        );
        assert_eq!(
            output,
            format!("editor\n{}\n", path.join("new/file").display())
        );
        assert!(!path.join("file").exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_uses_gio_when_xdg_open_cannot_start() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        stub(&path, "gio");
        let mut command = mka(&path);
        command.args(["-o", "dir/"]).env("PATH", &path);
        let dir = path.join("dir");
        assert_eq!(
            stdout(command.output().unwrap()),
            format!("gio\nopen\n{}\n", dir.display())
        );
        stub(&path, "xdg-open");
        assert_eq!(
            stdout(command.output().unwrap()),
            format!("xdg-open\n{}\n", dir.display())
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_defaults_to_open() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        stub(&path, "open");
        let output = mka(&path)
            .args(["-o", "dir/"])
            .env("PATH", &path)
            .output()
            .unwrap();
        assert_eq!(
            stdout(output),
            format!("open\n{}\n", path.join("dir").display())
        );
    }
}
