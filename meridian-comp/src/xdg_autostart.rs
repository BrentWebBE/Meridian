//! XDG autostart (issue #57): apps in `~/.config/autostart` and
//! `/etc/xdg/autostart` start with the session, as the freedesktop.org
//! Desktop Application Autostart specification describes.
//!
//! Reading the folders touches the disk, so it runs on a worker thread; the
//! main loop gets back the command lines to start.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Our name in `OnlyShowIn` / `NotShowIn` (and `XDG_CURRENT_DESKTOP`).
pub const DESKTOP_NAME: &str = "Meridian";

/// One entry worth starting: its file name and the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub file: String,
    pub argv: Vec<String>,
}

/// The autostart folders, most important first: the user's, then the
/// system's (`$XDG_CONFIG_DIRS`, default `/etc/xdg`).
pub fn folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let user = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home.map(|home| home.join(".config")));
    let system = std::env::var("XDG_CONFIG_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/etc/xdg".into());
    user.into_iter()
        .chain(
            system
                .split(':')
                .filter(|dir| dir.starts_with('/'))
                .map(PathBuf::from),
        )
        .map(|dir| dir.join("autostart"))
        .collect()
}

/// Every entry to start, from `folders` (most important first). A file name
/// seen in an earlier folder hides the same name in later ones, even when
/// the earlier one is not started (that is how a user turns off a system
/// entry: a copy with `Hidden=true`).
pub fn scan(
    folders: &[PathBuf],
    skip: &[String],
    has_program: impl Fn(&str) -> bool,
) -> Vec<Entry> {
    let mut by_name: BTreeMap<String, Option<Entry>> = BTreeMap::new();
    for folder in folders {
        let Ok(files) = std::fs::read_dir(folder) else {
            continue;
        };
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".desktop") || by_name.contains_key(&name) {
                continue;
            }
            let entry = std::fs::read_to_string(file.path())
                .ok()
                .and_then(|text| parse(&name, &text, &has_program));
            by_name.insert(name, entry);
        }
    }
    by_name
        .into_values()
        .flatten()
        .filter(|entry| !skip.contains(&entry.file))
        .collect()
}

/// Read one `.desktop` file; `None` when it must not start.
pub fn parse(file: &str, text: &str, has_program: impl Fn(&str) -> bool) -> Option<Entry> {
    let mut in_entry = false;
    let mut keys = BTreeMap::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            // Localised keys (`Name[nl]`) are not needed here.
            keys.entry(key.trim().to_string())
                .or_insert_with(|| value.trim().to_string());
        }
    }
    let get = |key: &str| keys.get(key).map(String::as_str);
    let is_true = |key: &str| get(key).is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let lists = |key: &str, name: &str| get(key).is_some_and(|v| v.split(';').any(|d| d == name));

    if get("Type").is_some_and(|t| t != "Application")
        || is_true("Hidden")
        || get("X-GNOME-Autostart-enabled").is_some_and(|v| v.eq_ignore_ascii_case("false"))
        || (get("OnlyShowIn").is_some() && !lists("OnlyShowIn", DESKTOP_NAME))
        || lists("NotShowIn", DESKTOP_NAME)
        || get("TryExec").is_some_and(|program| !has_program(program))
    {
        return None;
    }
    let argv = split_exec(get("Exec")?)?;
    // Terra's own programs are started by the session already.
    let program = Path::new(argv.first()?)
        .file_name()?
        .to_string_lossy()
        .into_owned();
    if program.starts_with("meridian-") {
        return None;
    }
    Some(Entry {
        file: file.to_string(),
        argv,
    })
}

/// Split an `Exec` value into arguments: double quotes group, backslash
/// escapes inside quotes, field codes (`%f`, `%U`, ...) are dropped and
/// `%%` is a percent sign. `None` for an unterminated quote or nothing left.
pub fn split_exec(exec: &str) -> Option<Vec<String>> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut chars = exec.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => current.push(chars.next()?),
            c if c.is_whitespace() && !quoted => {
                if started {
                    args.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            // `%%` is a percent sign; any other `%x` is a field code, with
            // nothing to fill in at login.
            '%' => {
                if chars.next()? == '%' {
                    current.push('%');
                    started = true;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if quoted {
        return None;
    }
    if started {
        args.push(current);
    }
    (!args.is_empty()).then_some(args)
}

/// Whether `program` can be run: an absolute path that exists, or a name
/// found on `PATH`.
pub fn on_path(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(text: &str) -> Option<Entry> {
        parse("app.desktop", text, |program| program == "present")
    }

    #[test]
    fn a_plain_entry_starts_with_field_codes_removed() {
        let got = entry("[Desktop Entry]\nType=Application\nName=App\nExec=app --minimized %U\n");
        assert_eq!(
            got.map(|e| e.argv),
            Some(vec!["app".to_string(), "--minimized".to_string()])
        );
    }

    #[test]
    fn every_skip_rule_holds() {
        let base = "[Desktop Entry]\nType=Application\nExec=app\n";
        assert!(entry(&format!("{base}Hidden=true\n")).is_none());
        assert!(entry(&format!("{base}X-GNOME-Autostart-enabled=false\n")).is_none());
        assert!(entry(&format!("{base}OnlyShowIn=GNOME;KDE;\n")).is_none());
        assert!(entry(&format!("{base}OnlyShowIn=GNOME;Meridian;\n")).is_some());
        assert!(entry(&format!("{base}NotShowIn=Meridian;\n")).is_none());
        assert!(entry(&format!("{base}TryExec=missing\n")).is_none());
        assert!(entry(&format!("{base}TryExec=present\n")).is_some());
        assert!(entry("[Desktop Entry]\nType=Link\nExec=app\n").is_none());
        assert!(
            entry("[Desktop Entry]\nType=Application\n").is_none(),
            "no Exec"
        );
        assert!(
            entry("[Desktop Entry]\nExec=/usr/bin/meridian-bar\n").is_none(),
            "ours"
        );
    }

    #[test]
    fn keys_of_other_groups_do_not_count() {
        let text =
            "[Desktop Entry]\nExec=app\n[Desktop Action quit]\nHidden=true\nExec=app --quit\n";
        assert_eq!(entry(text).map(|e| e.argv), Some(vec!["app".to_string()]));
    }

    #[test]
    fn quoting_and_percent_signs() {
        assert_eq!(
            split_exec(r#""/opt/My App/run" --title "a \"b\"" 100%% %F"#),
            Some(vec![
                "/opt/My App/run".into(),
                "--title".into(),
                r#"a "b""#.into(),
                "100%".into()
            ])
        );
        assert_eq!(split_exec("\"unterminated"), None);
        assert_eq!(split_exec("%U"), None);
    }

    #[test]
    fn a_user_file_hides_the_system_file_of_the_same_name() {
        let root =
            std::env::temp_dir().join(format!("meridian-autostart-test-{}", std::process::id()));
        let (user, system) = (root.join("user"), root.join("system"));
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&system).unwrap();
        std::fs::write(
            system.join("sync.desktop"),
            "[Desktop Entry]\nExec=sync-client\n",
        )
        .unwrap();
        std::fs::write(
            user.join("sync.desktop"),
            "[Desktop Entry]\nExec=sync-client\nHidden=true\n",
        )
        .unwrap();
        std::fs::write(
            system.join("dirs.desktop"),
            "[Desktop Entry]\nExec=xdg-user-dirs-update\n",
        )
        .unwrap();
        std::fs::write(system.join("chat.desktop"), "[Desktop Entry]\nExec=chat\n").unwrap();
        let found = scan(&[user, system], &["chat.desktop".to_string()], |_| true);
        std::fs::remove_dir_all(&root).unwrap();
        let files: Vec<_> = found.iter().map(|e| e.file.as_str()).collect();
        assert_eq!(
            files,
            ["dirs.desktop"],
            "sync is hidden by the user's copy, chat is skipped in the config"
        );
    }
}
