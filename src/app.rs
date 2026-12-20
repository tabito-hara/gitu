use std::borrow::Cow;
use std::io::Read;
use std::io::Write;
use std::ops::DerefMut;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::RwLock;
use std::time::Duration;

use arboard::Clipboard;
use crossterm::event;
use crossterm::event::Event;
use crossterm::event::KeyCode;
use crossterm::event::KeyModifiers;
use crossterm::event::MouseButton;
use crossterm::event::MouseEvent;
use crossterm::event::MouseEventKind;
use git2::Repository;

use crate::cli;
use crate::cmd_log::CmdLog;
use crate::cmd_log::CmdLogEntry;
use crate::config::Config;
use crate::error::Error;
use crate::file_watcher::FileWatcher;
use crate::item_data::Rev;
use crate::menu::Menu;
use crate::menu::PendingMenu;
use crate::ops::Op;
use crate::picker::PickerData;
use crate::picker::PickerItem;
use crate::picker::PickerState;
use crate::prompt;
use crate::screen;
use crate::screen::Screen;
use crate::term::Term;
use crate::text_input;
use crate::ui;

use super::Res;

pub(crate) struct State {
    pub repo: Rc<Repository>,
    pub config: Arc<Config>,
    pub pending_keys: Vec<(KeyModifiers, KeyCode)>,
    pub quit: bool,
    pub screens: Vec<Screen>,
    pub repo_buffers: Vec<PathBuf>,
    single_repo: bool,
    pub pending_menu: Option<PendingMenu>,
    pending_cmd: Option<(Child, Arc<RwLock<CmdLogEntry>>)>,
    enable_async_cmds: bool,
    pub current_cmd_log: CmdLog,
    pub prompt: prompt::Prompt,
    pub picker: Option<PickerState>,
    pub search: Option<String>,
    pub clipboard: Option<Clipboard>,
    needs_redraw: bool,
    file_watcher: Option<FileWatcher>,
    inhibit_close_menu: bool,
}

impl State {
    pub(crate) fn allows_op(&self, op: &Op) -> bool {
        !self.single_repo
            || !matches!(
                op,
                Op::OpenRepository
                    | Op::CloseRepository
                    | Op::SwitchRepository
                    | Op::SwitchRepositoryFromList
                    | Op::Quit
            )
    }
}

pub struct App {
    pub(crate) state: State,
}

impl App {
    pub fn create(
        repo: Rc<Repository>,
        size: (u16, u16),
        args: &cli::Args,
        config: Arc<Config>,
        enable_async_cmds: bool,
    ) -> Res<Self> {
        let screens = match args.command {
            Some(cli::Commands::Show { ref reference }) => {
                vec![screen::show::create(
                    Arc::clone(&config),
                    Rc::clone(&repo),
                    size,
                    reference.clone(),
                    None,
                )?]
            }
            Some(cli::Commands::Blame { ref rev, ref file }) => {
                vec![screen::blame::create(
                    Arc::clone(&config),
                    Rc::clone(&repo),
                    size,
                    file.clone(),
                    rev.clone(),
                    None,
                )?]
            }
            None => vec![screen::status::create(
                Arc::clone(&config),
                Rc::clone(&repo),
                size,
            )?],
        };

        let pending_menu = root_menu(&config).map(PendingMenu::init);
        let repo_buffers = if args.single_repo {
            Vec::new()
        } else {
            repo.workdir()
                .map(|path| vec![canonicalize_repo_path(path)])
                .unwrap_or_default()
        };

        let clipboard = Clipboard::new()
            .inspect_err(|e| log::warn!("Couldn't initialize clipboard: {e}"))
            .ok();

        let mut app = Self {
            state: State {
                repo,
                config,
                pending_keys: vec![],
                enable_async_cmds,
                quit: false,
                screens,
                repo_buffers,
                single_repo: args.single_repo,
                pending_cmd: None,
                pending_menu,
                current_cmd_log: CmdLog::new(),
                prompt: prompt::Prompt::new(),
                picker: None,
                search: None,
                clipboard,
                file_watcher: None,
                needs_redraw: true,
                inhibit_close_menu: false,
            },
        };

        app.state.file_watcher = app.init_file_watcher()?;
        Ok(app)
    }

    fn init_file_watcher(&mut self) -> Res<Option<FileWatcher>> {
        if !self.state.config.general.refresh_on_file_change.enabled {
            return Ok(None);
        }

        let hiding_untracked_files = !self
            .state
            .repo
            .config()
            .map_err(Error::ReadGitConfig)?
            .get_bool("status.showUntrackedFiles")
            .unwrap_or(true);

        if hiding_untracked_files {
            self.display_info("File watcher disabled (status.showUntrackedFiles is off)");

            return Ok(None);
        }

        Ok(
            FileWatcher::new(self.state.repo.workdir().expect("Bare repos unhandled"))
                .inspect_err(|err| {
                    self.display_error(err.to_string());
                    self.display_info("File watcher disabled");
                })
                .ok(),
        )
    }

    pub fn run(&mut self, term: &mut Term, max_tick_delay: Duration) -> Res<()> {
        while !self.state.quit {
            let event = if term.poll_event(max_tick_delay)? {
                Some(term.read_event()?)
            } else {
                None
            };

            self.update(term, event)?;
        }

        Ok(())
    }

    pub fn update(&mut self, term: &mut Term, event: Option<Event>) -> Res<()> {
        if let Some(e) = event {
            self.handle_event(term, e)?;
        }

        if let Some(file_watcher) = &mut self.state.file_watcher
            && file_watcher.pending_updates()
        {
            self.update_screens()?;
        }

        let handle_pending_cmd_result = self.handle_pending_cmd();
        self.handle_result(handle_pending_cmd_result)?;

        if self.state.needs_redraw {
            self.redraw_now(term)?;
        }

        Ok(())
    }

    pub fn update_screens(&mut self) -> Res<()> {
        for screen in &mut self.state.screens {
            screen.refresh()?;
        }

        self.stage_redraw();
        Ok(())
    }

    pub(crate) fn switch_repo(&mut self, path: &Path, size: (u16, u16)) -> Res<()> {
        if self.state.pending_cmd.is_some() {
            return Err(Error::CmdAlreadyRunning);
        }

        let repo = Rc::new(Repository::discover(path).map_err(Error::OpenRepo)?);
        let repo_path = repo.workdir().ok_or(Error::NoRepoWorkdir)?;
        let repo_path = canonicalize_repo_path(repo_path);
        let screens = vec![screen::status::create(
            Arc::clone(&self.state.config),
            Rc::clone(&repo),
            size,
        )?];

        self.state.repo = repo;
        self.state.screens = screens;
        self.state.pending_menu = root_menu(&self.state.config).map(PendingMenu::init);
        self.state.pending_keys.clear();
        self.state.prompt.reset();
        self.state.picker = None;
        self.state.search = None;
        self.state.file_watcher = self.init_file_watcher()?;
        self.record_repo_buffer(repo_path.clone());
        self.display_info(format!("Switched to repository: {}", repo_path.display()));
        self.stage_redraw();

        Ok(())
    }

    fn record_repo_buffer(&mut self, path: PathBuf) {
        self.state.repo_buffers.retain(|existing| existing != &path);
        self.state.repo_buffers.insert(0, path);
    }

    pub(crate) fn close_repository(&mut self, term: &mut Term) -> Res<()> {
        if self.state.pending_cmd.is_some() {
            return Err(Error::CmdAlreadyRunning);
        }
        let current =
            canonicalize_repo_path(self.state.repo.workdir().ok_or(Error::NoRepoWorkdir)?);
        if let Some(next) = self
            .state
            .repo_buffers
            .iter()
            .find(|path| **path != current)
            .cloned()
        {
            self.switch_repo(&next, term.size().map_err(Error::Term)?)?;
            self.state.repo_buffers.retain(|path| *path != current);
            return Ok(());
        }

        let base = std::env::current_dir().map_err(Error::FindGitDir)?;
        self.state.repo_buffers.clear();
        self.state.screens.clear();
        self.state.file_watcher = None;
        self.state.pending_keys.clear();
        self.state.pending_menu = None;
        self.state.prompt.reset();
        self.state.picker = None;
        self.state.search = None;
        self.state.current_cmd_log.clear();
        self.state.quit = true;

        match crate::repository::select_repository(term, &self.state.config, &base)? {
            Some(repo) => {
                let path = repo.workdir().ok_or(Error::NoRepoWorkdir)?.to_path_buf();
                self.switch_repo(&path, term.size().map_err(Error::Term)?)?;
                self.state.quit = false;
                Ok(())
            }
            None => Ok(()),
        }
    }

    pub fn handle_event(&mut self, term: &mut Term, event: Event) -> Res<()> {
        match event {
            Event::Resize(w, h) => {
                for screen in self.state.screens.iter_mut() {
                    screen.resize(w, h)?;
                }

                self.stage_redraw();
                Ok(())
            }
            Event::Mouse(ref mouse) => {
                if self.state.config.general.mouse_support
                    && self.handle_mouse_input(term, mouse)?
                {
                    self.stage_redraw();
                }
                Ok(())
            }
            Event::Key(mut key) => {
                if self.state.pending_cmd.is_none() {
                    self.state.current_cmd_log.clear();
                }

                if self.state.pending_cmd.is_none() {
                    self.state.current_cmd_log.clear();
                }

                // The character received in the KeyEvent changes as shift is pressed,
                // e.g. '/' becomes '?' on a US keyboard. So just ignore SHIFT.
                key.modifiers = key.modifiers.difference(KeyModifiers::SHIFT);

                if self.state.picker.is_some() {
                    self.handle_picker_input(key);
                } else if self.state.prompt.state.focused {
                    self.state.prompt.state.handle_key_event(key);
                } else {
                    self.handle_key_input(term, key)?;
                }

                self.stage_redraw();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub fn redraw_now(&mut self, term: &mut Term) -> Res<()> {
        if self.state.screens.last_mut().is_some() {
            ui::ui(term, &mut self.state)?;
            self.state.needs_redraw = false;
        };

        Ok(())
    }

    pub fn stage_redraw(&mut self) {
        self.state.needs_redraw = true;
    }

    fn handle_key_input(&mut self, term: &mut Term, key: event::KeyEvent) -> Res<()> {
        if key.kind != event::KeyEventKind::Press {
            return Ok(());
        }

        let menu = match &self.state.pending_menu {
            None => Menu::Root,
            Some(menu) if menu.menu == Menu::Help => Menu::Root,
            Some(menu) => menu.menu,
        };

        // A close key cancels an unfinished key sequence without closing the
        // view underneath it.
        if !self.state.pending_keys.is_empty()
            && self
                .state
                .config
                .bindings
                .match_bindings(&menu, &[(key.modifiers, key.code)])
                .any(|binding| binding.keys.len() == 1 && matches!(binding.op, Op::Close))
        {
            self.state.pending_keys.clear();
            self.close_menu();
            return Ok(());
        }

        self.state.pending_keys.push((key.modifiers, key.code));

        let root = Menu::Root;
        let matching_bindings = self
            .state
            .config
            .bindings
            .match_bindings(&menu, &self.state.pending_keys)
            .chain(
                self.state
                    .config
                    .bindings
                    .match_bindings(&root, &self.state.pending_keys)
                    .filter(|binding| menu != root && matches!(binding.op, Op::Quit)),
            )
            .collect::<Vec<_>>();

        match matching_bindings[..] {
            [binding] => {
                if binding.keys == self.state.pending_keys {
                    let op = binding.op.clone();
                    self.state.pending_keys.clear();
                    if self.state.single_repo
                        && matches!(op, Op::Close)
                        && key.code == KeyCode::Char('q')
                        && self.state.screens.len() == 1
                        && self.state.pending_menu.as_ref().map(|pending| pending.menu)
                            == root_menu(&self.state.config)
                    {
                        self.state.quit = true;
                    } else {
                        self.handle_op(op, term)?;
                    }
                }
            }
            [] => self.state.pending_keys.clear(),
            [_, ..] => (),
        }

        Ok(())
    }

    fn handle_mouse_input(&mut self, term: &mut Term, mouse: &MouseEvent) -> Res<bool> {
        let header_height = u16::from(self.state.config.general.show_repository_header.enabled);
        if matches!(mouse.kind, MouseEventKind::Down(_)) && mouse.row < header_height {
            return Ok(false);
        }
        let click_y = mouse.row.saturating_sub(header_height) as usize;
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if self.screen().is_valid_screen_line(click_y) {
                    let old_selected_item_id = self.screen().get_selected_item().id;
                    self.handle_op(Op::MoveToScreenLine(click_y), term)?;
                    let new_selected_item = self.screen().get_selected_item();

                    if old_selected_item_id == new_selected_item.id {
                        // If the item clicked was already the current item, then try to
                        // toggle it if it's a section or show it.
                        if new_selected_item.data.is_section() {
                            self.handle_op(Op::ToggleSection, term)?;
                        } else {
                            self.handle_op(Op::Show, term)?;
                        }
                    }
                }
            }
            MouseEventKind::Down(MouseButton::Right) => {
                if self.screen().is_valid_screen_line(click_y) {
                    self.handle_op(Op::MoveToScreenLine(click_y), term)?;
                    self.handle_op(Op::Show, term)?;
                }
            }
            MouseEventKind::ScrollUp => {
                let scroll_lines = self.state.config.general.mouse_scroll_lines;
                if scroll_lines > 0 {
                    self.screen_mut().scroll_view_up(scroll_lines);
                }
            }
            MouseEventKind::ScrollDown => {
                let scroll_lines = self.state.config.general.mouse_scroll_lines;
                if scroll_lines > 0 {
                    self.screen_mut().scroll_view_down(scroll_lines);
                }
            }
            _ => return Ok(false),
        }

        Ok(true)
    }

    pub(crate) fn handle_op(&mut self, op: Op, term: &mut Term) -> Res<()> {
        if !self.state.allows_op(&op) {
            return Ok(());
        }
        let screen_ref = self.screen();
        let item_data = &screen_ref.get_selected_item().data;
        let implementation = op.clone().implementation();

        if let Some(mut action) = implementation.get_action(item_data) {
            let result = Rc::get_mut(&mut action).unwrap()(self, term);
            self.handle_result(result)?;
            if !self.state.inhibit_close_menu {
                self.close_menu();
            }
            self.state.inhibit_close_menu = false;
        }

        Ok(())
    }

    fn handle_result<T>(&mut self, result: Res<T>) -> Res<()> {
        match result {
            Ok(_) => Ok(()),
            Err(Error::NoMoreEvents) => Err(Error::NoMoreEvents),
            Err(Error::PromptAborted) => Ok(()),
            Err(error) => {
                self.state
                    .current_cmd_log
                    .push(CmdLogEntry::Error(error.to_string()));

                Ok(())
            }
        }
    }

    pub fn close_menu(&mut self) {
        self.state.pending_menu = root_menu(&self.state.config).map(PendingMenu::init)
    }

    pub fn inhibit_close_menu(&mut self) {
        self.state.inhibit_close_menu = true;
    }

    pub(crate) fn screen_mut(&mut self) -> &mut Screen {
        self.state.screens.last_mut().expect("No screen")
    }

    pub(crate) fn screen(&self) -> &Screen {
        self.state.screens.last().expect("No screen")
    }

    /// Displays an `Info` message to the CmdLog.
    pub fn display_info<S: Into<Cow<'static, str>>>(&mut self, message: S) {
        self.state
            .current_cmd_log
            .push(CmdLogEntry::Info(message.into().into_owned()));
    }

    /// Displays an `Error` message to the CmdLog.
    pub fn display_error<S: Into<Cow<'static, str>>>(&mut self, message: S) {
        self.state
            .current_cmd_log
            .push(CmdLogEntry::Error(message.into().into_owned()));
    }

    /// Runs a `Command` and handles its output.
    /// Will block awaiting its completion.
    pub fn run_cmd(&mut self, term: &mut Term, input: &[u8], cmd: Command) -> Res<()> {
        self.run_cmd_async(term, input, cmd)?;
        self.await_pending_cmd()?;
        self.handle_pending_cmd()?;
        Ok(())
    }

    /// Runs a `Command` and handles its output asynchronously (if async commands are enabled).
    /// Will return `Ok(())` if one is already running.
    pub fn run_cmd_async(&mut self, term: &mut Term, input: &[u8], mut cmd: Command) -> Res<()> {
        cmd.env("CLICOLOR_FORCE", "1"); // No guarantee, but modern tools seem to implement this

        if self.state.pending_cmd.is_some() {
            return Err(Error::CmdAlreadyRunning);
        }

        cmd.current_dir(self.state.repo.workdir().expect("No workdir"));

        cmd.stdin(Stdio::piped());
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());

        let log_entry = self.state.current_cmd_log.push_cmd(&cmd);

        ui::ui(term, &mut self.state)?;

        let mut child = cmd.spawn().map_err(Error::SpawnCmd)?;

        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input)
            .map_err(Error::Term)?;

        self.state.pending_cmd = Some((child, log_entry));

        if !self.state.enable_async_cmds {
            self.await_pending_cmd()?;
        }

        Ok(())
    }

    fn await_pending_cmd(&mut self) -> Res<()> {
        if let Some((child, _)) = &mut self.state.pending_cmd {
            child.wait().map_err(Error::CouldntAwaitCmd)?;
        }
        Ok(())
    }

    /// Handles any pending_cmd in State without blocking. Returns `true` if a cmd was handled.
    fn handle_pending_cmd(&mut self) -> Res<()> {
        let Some((ref mut child, ref mut log_rwlock)) = self.state.pending_cmd else {
            return Ok(());
        };

        let Some(status) = child.try_wait().map_err(Error::CouldntAwaitCmd)? else {
            return Ok(());
        };

        log::debug!("pending cmd finished with {status:?}");

        let result = write_child_output_to_log(log_rwlock, child, status);
        self.state.pending_cmd = None;
        self.update_screens()?;
        result?;

        Ok(())
    }

    pub fn run_cmd_interactive(&mut self, term: &mut Term, mut cmd: Command) -> Res<()> {
        cmd.env("CLICOLOR_FORCE", "1"); // No guarantee, but modern tools seem to implement this

        if self.state.pending_cmd.is_some() {
            return Err(Error::CmdAlreadyRunning);
        }

        cmd.current_dir(self.state.repo.workdir().ok_or(Error::NoRepoWorkdir)?);

        self.state
            .current_cmd_log
            .push_cmd_with_output(&cmd, "\n".into());
        self.redraw_now(term)?;

        eprint!("\r");

        // Redirect stderr so we can capture it via `Child::wait_with_output()`
        cmd.stderr(Stdio::piped());

        let _handoff = ForegroundInput::begin(self.state.single_repo).map_err(Error::Term)?;
        term.reset_term_stay_on_alt_screeen(&self.state.config)
            .map_err(Error::Term)?;

        let mut child = cmd.spawn().map_err(Error::SpawnCmd)?;

        // Drop stdin as `Child::wait_with_output` would
        drop(child.stdin.take());

        let mut stderr = Vec::new();

        tee(
            child.stderr.as_mut(),
            &mut [&mut std::io::stderr(), &mut stderr],
        )
        .map_err(Error::Term)?;

        let status = child.wait().map_err(Error::CouldntAwaitCmd)?;

        term.setup_term(&self.state.config).map_err(Error::Term)?;

        let out_utf8 = String::from_utf8(strip_ansi_escapes::strip(stderr.clone()))
            .expect("Error turning command output to String")
            .into();

        self.state.current_cmd_log.clear();
        self.state
            .current_cmd_log
            .push_cmd_with_output(&cmd, out_utf8);

        term.clear().map_err(Error::Term)?;
        self.update_screens()?;

        if !status.success() {
            return Err(Error::CmdBadExit(
                format!(
                    "{} {}",
                    cmd.get_program().to_string_lossy(),
                    cmd.get_args()
                        .map(|arg| arg.to_string_lossy())
                        .collect::<String>()
                ),
                status.code(),
            ));
        }

        Ok(())
    }

    pub fn hide_menu(&mut self) {
        if let Some(ref mut menu) = self.state.pending_menu {
            menu.is_hidden = true;
        }
    }

    fn unhide_menu(&mut self) {
        if let Some(ref mut menu) = self.state.pending_menu {
            menu.is_hidden = false;
        }
    }

    pub(crate) fn selected_rev(&self) -> Option<Rev> {
        self.screen().get_selected_item().data.rev()
    }

    pub(crate) fn prompt(&mut self, term: &mut Term, params: &PromptParams) -> Res<String> {
        let prompt_text = if let Some(default) = (params.create_default_value)(self) {
            format!("{} (default {}):", params.prompt, default).into()
        } else {
            format!("{}:", params.prompt).into()
        };

        if params.hide_menu {
            self.hide_menu();
        }

        self.state.prompt.set(prompt::PromptData { prompt_text });
        if let Some(value) = &params.initial_value {
            self.state.prompt.state.set_value(value.clone());
        }
        let result = self.handle_prompt(term, params);

        self.unhide_menu();
        self.state.prompt.reset();

        result
    }

    fn handle_prompt(&mut self, term: &mut Term, params: &PromptParams) -> Res<String> {
        self.redraw_now(term)?;

        loop {
            let event = term.read_event()?;
            if let Event::Key(key) = &event {
                if key.kind == event::KeyEventKind::Release {
                    continue;
                }
                if key.code == KeyCode::Tab
                    && let Some(complete) = &params.complete
                {
                    let input = self.state.prompt.state.value.clone();
                    let mut candidates = complete(self, &input);
                    candidates.sort();
                    candidates.dedup();
                    let mut selected_from_list = false;
                    let value = match candidates.len() {
                        0 => None,
                        1 => candidates.pop(),
                        _ => {
                            let items = candidates
                                .into_iter()
                                .map(|value| {
                                    PickerItem::new(value.clone(), PickerData::Item(value))
                                })
                                .collect();
                            let prompt_data = self.state.prompt.data.take();
                            let mut picker = PickerState::new(params.prompt, items, false);
                            let result = if params.refresh_completions {
                                picker.input_state.set_value(input);
                                picker.update_filter();
                                self.state.picker = Some(picker);
                                let result = self.handle_picker(term, Some(complete));
                                self.state.picker = None;
                                result
                            } else {
                                self.pick(term, picker)
                            };
                            self.state.prompt.data = prompt_data;
                            match result? {
                                Some(PickerData::Item(value)) => {
                                    selected_from_list = true;
                                    Some(value)
                                }
                                _ => None,
                            }
                        }
                    };
                    if let Some(value) = value {
                        let submit = params.submit_completion
                            || (selected_from_list
                                && params
                                    .submit_selection
                                    .as_ref()
                                    .is_some_and(|submit| submit(self, &value)));
                        self.state.prompt.state.set_value(value);
                        if submit {
                            return get_prompt_result(params, self);
                        }
                    }
                    self.redraw_now(term)?;
                    continue;
                }
            }
            self.handle_event(term, event)?;

            if self.state.prompt.state.status == text_input::Status::Done {
                return get_prompt_result(params, self);
            } else if self.state.prompt.state.status == text_input::Status::Aborted {
                return Err(Error::PromptAborted);
            }

            self.redraw_now(term)?;
        }
    }

    pub fn confirm(&mut self, term: &mut Term, prompt: &'static str) -> Res<()> {
        self.hide_menu();
        self.state.prompt.set(prompt::PromptData {
            prompt_text: prompt.into(),
        });

        let result = self.handle_confirm(term);

        self.unhide_menu();
        self.state.prompt.reset();

        result
    }

    fn handle_confirm(&mut self, term: &mut Term) -> Res<()> {
        self.redraw_now(term)?;
        loop {
            let event = term.read_event()?;
            self.handle_event(term, event)?;

            if self.state.prompt.state.status != text_input::Status::Pending {
                return Err(Error::PromptAborted);
            }

            match self.state.prompt.state.value.as_str() {
                "y" => {
                    return Ok(());
                }
                "" => (),
                _ => {
                    return Err(Error::PromptAborted);
                }
            }

            self.redraw_now(term)?;
        }
    }

    /// Show a picker and wait for user to select an item or cancel.
    ///
    /// Returns:
    /// - `Ok(Some(data))` - User selected an item
    /// - `Ok(None)` - User cancelled (Esc or Ctrl-C)
    /// - `Err(e)` - An error occurred
    ///
    /// # Example
    /// ```ignore
    /// let items = vec![
    ///     PickerItem::new("main", PickerData::Item("main".to_string())),
    ///     PickerItem::new("develop", PickerData::Item("develop".to_string())),
    /// ];
    /// let picker = PickerState::new("Select branch", items, false);
    ///
    /// match app.pick(term, picker)? {
    ///     Some(PickerData::Item(name)) => {
    ///         // User selected a branch
    ///         println!("Selected: {}", name);
    ///     }
    ///     Some(PickerData::CustomInput(_)) => {
    ///         // Should not happen when allow_custom_input is false
    ///     }
    ///     None => {
    ///         // User cancelled
    ///         println!("Cancelled");
    ///     }
    /// }
    /// ```
    pub fn pick(&mut self, term: &mut Term, picker_state: PickerState) -> Res<Option<PickerData>> {
        self.state.picker = Some(picker_state);
        let result = self.handle_picker(term, None);

        self.state.picker = None;

        result
    }

    fn handle_picker(
        &mut self,
        term: &mut Term,
        complete: Option<&CompletionFn>,
    ) -> Res<Option<PickerData>> {
        self.redraw_now(term)?;

        loop {
            let previous_input = self
                .state
                .picker
                .as_ref()
                .map(|picker| picker.pattern().to_string());
            let event = term.read_event()?;
            self.handle_event(term, event)?;

            if let Some(complete) = complete
                && let Some(input) = self
                    .state
                    .picker
                    .as_ref()
                    .map(|picker| picker.pattern().to_string())
                && previous_input.as_ref() != Some(&input)
            {
                let mut candidates = complete(self, &input);
                candidates.sort();
                candidates.dedup();
                let items = candidates
                    .into_iter()
                    .map(|value| PickerItem::new(value.clone(), PickerData::Item(value)))
                    .collect();
                if let Some(picker) = &mut self.state.picker {
                    picker.set_items(items);
                }
            }

            if let Some(ref picker) = self.state.picker {
                if picker.is_done() {
                    // User selected an item
                    return Ok(picker.selected().map(|item| item.data.clone()));
                } else if picker.is_cancelled() {
                    // User cancelled - this is not an error
                    return Ok(None);
                }
            }

            self.redraw_now(term)?;
        }
    }

    fn handle_picker_input(&mut self, key: event::KeyEvent) {
        if let Some(ref mut picker) = self.state.picker {
            picker.handle_key_event(key, &self.state.config.picker_bindings);
        }
    }
}

fn canonicalize_repo_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn get_prompt_result(params: &PromptParams, app: &mut App) -> Res<String> {
    let input = app.state.prompt.state.value.as_str();
    let default_value = (params.create_default_value)(app);

    let value = match (input, &default_value) {
        ("", None) => "",
        ("", Some(selected)) => selected,
        (value, _) => value,
    };

    Ok(value.to_string())
}

fn tee(maybe_input: Option<&mut impl Read>, outputs: &mut [&mut dyn Write]) -> std::io::Result<()> {
    let Some(input) = maybe_input else {
        return Ok(());
    };

    let mut buf = [0u8; 1024];

    loop {
        let num_read = input.read(&mut buf)?;
        if num_read == 0 {
            break;
        }

        let buf = &buf[..num_read];
        for output in &mut *outputs {
            output.write_all(buf)?;
        }
    }

    Ok(())
}

// The embedded host reserves keys while gitu is focused. An interactive
// command, such as a commit editor, temporarily gets the whole keyboard.
struct ForegroundInput(Option<PathBuf>);

impl ForegroundInput {
    fn begin(embedded: bool) -> std::io::Result<Self> {
        if let Some(directory) = std::env::var_os("GITU_EMLITE_VISIT_DIR").filter(|_| embedded) {
            let path = PathBuf::from(directory).join("foreground-input");
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            return Ok(Self(Some(path)));
        }
        Ok(Self(None))
    }
}

impl Drop for ForegroundInput {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub(crate) fn root_menu(config: &Config) -> Option<Menu> {
    if config.general.always_show_help.enabled {
        Some(Menu::Help)
    } else {
        None
    }
}

fn write_child_output_to_log(
    log_rwlock: &mut Arc<RwLock<CmdLogEntry>>,
    child: &mut Child,
    status: std::process::ExitStatus,
) -> Res<()> {
    let mut log = log_rwlock.write().unwrap();

    let CmdLogEntry::Cmd { args, out: out_log } = log.deref_mut() else {
        unreachable!("pending_cmd is always CmdLogEntry::Cmd variant");
    };

    drop(child.stdin.take());

    let mut out_bytes = vec![];
    log::debug!("Reading stderr");

    child
        .stderr
        .take()
        .unwrap()
        .read_to_end(&mut out_bytes)
        .map_err(Error::CouldntReadCmdOutput)?;

    child
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut out_bytes)
        .map_err(Error::CouldntReadCmdOutput)?;

    let out_string = String::from_utf8_lossy(&out_bytes).to_string();
    *out_log = Some(out_string.into());

    if !status.success() {
        return Err(Error::CmdBadExit(args.to_string(), status.code()));
    }

    Ok(())
}

type DefaultFn = Box<dyn Fn(&App) -> Option<String>>;
type CompletionFn = Box<dyn Fn(&App, &str) -> Vec<String>>;
type SubmitSelectionFn = Box<dyn Fn(&App, &str) -> bool>;

pub(crate) struct PromptParams {
    pub prompt: &'static str,
    pub create_default_value: DefaultFn,
    pub initial_value: Option<String>,
    pub hide_menu: bool,
    pub complete: Option<CompletionFn>,
    pub refresh_completions: bool,
    pub submit_completion: bool,
    pub submit_selection: Option<SubmitSelectionFn>,
}

impl Default for PromptParams {
    fn default() -> Self {
        Self {
            prompt: "",
            create_default_value: Box::new(|_| None),
            initial_value: None,
            hide_menu: true,
            complete: None,
            refresh_completions: false,
            submit_completion: false,
            submit_selection: None,
        }
    }
}
