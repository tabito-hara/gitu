use super::OpTrait;
use crate::{
    Action,
    app::State,
    error::Error,
    item_data::{ItemData, Ref},
    screen,
};
use core::str;
use std::{path::Path, process::Command, rc::Rc, sync::Arc};

pub(crate) struct Show;
impl OpTrait for Show {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        match target {
            ItemData::RebaseStep(step) => {
                step.oid.clone().and_then(|oid| goto_show_screen(oid, None))
            }
            ItemData::Commit { oid, .. }
            | ItemData::Reference {
                kind: Ref::Tag(oid),
                ..
            }
            | ItemData::Reference {
                kind: Ref::Head(oid),
                ..
            } => goto_show_screen(oid.clone(), None),
            ItemData::BlameHeader {
                commit_hash,
                file_path,
                line_num,
                ..
            } if !is_null_oid(commit_hash) => {
                goto_show_screen(commit_hash.clone(), Some((file_path.clone(), *line_num)))
            }
            ItemData::BlameCodeLine {
                commit_hash,
                file_path,
                orig_line_num,
                ..
            } if !is_null_oid(commit_hash) => goto_show_screen(
                commit_hash.clone(),
                Some((file_path.clone(), *orig_line_num)),
            ),
            ItemData::Untracked(u) => editor(u.as_path(), None),
            ItemData::Delta { diff, file_i, .. } => {
                let file_path = &diff.file_diffs[*file_i].header.new_file;
                let path: &str = &file_path.fmt(&diff.text);
                editor(Path::new(path), None)
            }
            ItemData::Hunk {
                diff,
                file_i,
                hunk_i,
            } => {
                let file_path = &diff.file_diffs[*file_i].header.new_file;
                let path: &str = &file_path.fmt(&diff.text);
                editor(
                    Path::new(path),
                    Some(diff.file_line_of_first_diff(*file_i, *hunk_i) as u32),
                )
            }
            ItemData::HunkLine {
                diff,
                file_i,
                hunk_i,
                line_i,
                ..
            } => {
                let file_path = &diff.file_diffs[*file_i].header.new_file;
                let path: &str = &file_path.fmt(&diff.text);
                editor(
                    Path::new(path),
                    Some(diff.hunk_line_new_file_num(*file_i, *hunk_i, *line_i)),
                )
            }
            ItemData::Stash { stash_ref, .. } => goto_show_stash_screen(stash_ref.clone()),
            _ => None,
        }
    }
    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, _state: &State) -> String {
        "Show".into()
    }
}

fn goto_show_screen(r: String, target: Option<(String, u32)>) -> Option<Action> {
    Some(Rc::new(move |app, term| {
        app.state.screens.push(
            screen::show::create(
                Arc::clone(&app.state.config),
                Rc::clone(&app.state.repo),
                term.size().map_err(Error::Term)?,
                r.clone(),
                target.clone(),
            )
            .expect("Couldn't create screen"),
        );
        Ok(())
    }))
}

fn goto_show_stash_screen(stash_ref: String) -> Option<Action> {
    Some(Rc::new(move |app, term| {
        app.state.screens.push(
            screen::show_stash::create(
                Arc::clone(&app.state.config),
                Rc::clone(&app.state.repo),
                term.size().map_err(Error::Term)?,
                stash_ref.clone(),
            )
            .expect("Couldn't create stash screen"),
        );
        Ok(())
    }))
}

fn is_null_oid(hash: &str) -> bool {
    hash.chars().all(|c| c == '0')
}

pub(crate) const EDITOR_VARS: [&str; 4] = ["GITU_SHOW_EDITOR", "VISUAL", "EDITOR", "GIT_EDITOR"];
fn editor(file: &Path, maybe_line: Option<u32>) -> Option<Action> {
    let file = file.to_path_buf();

    Some(Rc::new(move |app, term| {
        #[cfg(unix)]
        if let Some(directory) = std::env::var_os("GITU_EMLITE_VISIT_DIR") {
            let root = app.state.repo.workdir().ok_or(Error::NoRepoWorkdir)?;
            return visit_in_emlite(Path::new(&directory), &root.join(&file), maybe_line)
                .map_err(Error::VisitInEmlite);
        }

        let cmd = if let Some(emlite) = std::env::var_os("GITU_EMLITE") {
            let mut cmd = Command::new(emlite);
            if let Some(line) = maybe_line.filter(|line| *line > 0) {
                cmd.arg("--line").arg(line.to_string());
            }
            cmd.arg("--").arg(&file);
            cmd
        } else {
            let editor = EDITOR_VARS
                .into_iter()
                .find_map(|var| std::env::var(var).ok())
                .unwrap_or_else(|| "vi".to_string());
            let file = file.to_str().unwrap();
            if cfg!(windows) {
                parse_editor_command_windows(&editor, file, maybe_line)
            } else {
                parse_editor_command(&editor, file, maybe_line)
            }
        };

        app.run_cmd_interactive(term, cmd)?;
        app.update_screens()
    }))
}

#[cfg(unix)]
fn visit_in_emlite(directory: &Path, path: &Path, line: Option<u32>) -> std::io::Result<()> {
    use std::{fs, os::unix::ffi::OsStrExt};

    // The receiver expects a big-endian line number and an absolute Unix path.
    let request = [
        &line.unwrap_or_default().to_be_bytes(),
        path.as_os_str().as_bytes(),
    ]
    .concat();
    // Publish a complete request so the editor never reads a partial path.
    let pending = directory.join("pending");
    fs::write(&pending, request)?;
    fs::rename(pending, directory.join("visit"))
}

fn parse_editor_command(editor: &str, file: &str, maybe_line: Option<u32>) -> Command {
    let args = &editor.split_whitespace().collect::<Vec<_>>();
    let mut cmd = Command::new(args[0]);

    cmd.args(&args[1..]);
    cmd.args(line_args(file, maybe_line, args[0].to_lowercase()));
    cmd
}

fn parse_editor_command_windows(editor: &str, file: &str, maybe_line: Option<u32>) -> Command {
    let args = &editor.split_whitespace().collect::<Vec<_>>();
    let mut cmd = Command::new("cmd");
    cmd.arg("/C");
    cmd.arg(args[0]);

    cmd.args(&args[1..]);
    cmd.args(line_args(file, maybe_line, args[0].to_lowercase()));
    cmd
}

fn line_args(file: &str, maybe_line: Option<u32>, lower: String) -> Vec<String> {
    if let Some(line) = maybe_line {
        if lower.ends_with("vi")
            || lower.ends_with("vim")
            || lower.ends_with("nvim")
            || lower.ends_with("nano")
            || lower.ends_with("micro")
            || lower.ends_with("nvr")
            || lower.ends_with("kak")
        {
            vec![format!("+{line}"), file.to_string()]
        } else {
            vec![format!("{file}:{line}")]
        }
    } else {
        vec![file.to_string()]
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    #[test]
    fn parse_editor_command_test() {
        let cmd = super::parse_editor_command("/bin/nAnO -f", "README.md", Some(42));
        assert_eq!(cmd.get_program(), OsStr::new("/bin/nAnO"));
        assert_eq!(
            &cmd.get_args().collect::<Vec<_>>(),
            &["-f", "+42", "README.md"]
        );
    }

    #[test]
    fn parse_editor_command_test_windows() {
        let cmd = super::parse_editor_command_windows("/bin/nAnO -f", "README.md", Some(42));
        assert_eq!(cmd.get_program(), OsStr::new("cmd"));
        assert_eq!(
            &cmd.get_args().collect::<Vec<_>>(),
            &["/C", "/bin/nAnO", "-f", "+42", "README.md"]
        );
    }
}
