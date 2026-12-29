//! The main window (Design/spec/shell.md): title bar with the Serval pill, the sidebar, and the current screen with
//! its run bar.

use crate::i18n::Language;
use crate::i18n::t;
use crate::results;
use crate::run::{Outcome, Run};
use crate::run_bar::{Bar, Tone, run_bar};
use crate::runner::Running;
use crate::screens::capture::CaptureForm;
use crate::screens::extract::ExtractForm;
use crate::screens::form::FolderCount;
use crate::screens::observe::ObserveForm;
use crate::screens::simple::{self, SimpleForm};
use crate::screens::translate::TranslateForm;
use crate::screens::update::UpdateForm;
use crate::screens::{Form, ScreenId, groups, maintenance_items};
use crate::scroll_area::with_scrollbar;
use crate::serval::{self, ServalStatus};
use crate::settings::{Appearance, Settings};
use crate::theme;
use crate::theme::TokensExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::theme::ThemeMode;
use gpui_kit::component::{ActiveTheme, Icon, Sizable as _, StyledExt, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

actions!(waxbill, [RunCommand, StopCommand, OpenSettings, ToggleHelp]);

pub fn bind_keys(cx: &mut App) {
    // GPUI 0.3 resolves the secondary modifier only with a host OS.
    let shortcut = |keys: &str, action: Box<dyn Action>| {
        KeyBinding::load(keys, action, None, false, None, cx).expect("valid Waxbill shortcut")
    };
    cx.bind_keys([
        shortcut("secondary-enter", Box::new(RunCommand)),
        shortcut("secondary-.", Box::new(StopCommand)),
        shortcut("secondary-,", Box::new(OpenSettings)),
        KeyBinding::new("f1", ToggleHelp, None),
    ]);
}

const APP_ICON: &[u8] = include_bytes!("../assets/icons/io.github.wsyxbcl.waxbill.png");

/// Named states from the design boards (`data-state`), opened with `--design-state <name>` so screenshots can be
/// compared with the boards.
pub const DESIGN_STATES: &[&str] = &[
    "observe-ready",
    "dark-observe-ready",
    "first-run",
    "settings-ready",
    "settings-unsupported",
    "capture-ready",
    "xmp-init",
    "xmp-backups",
    "volunteer-progress",
    "media-redaction",
    "transcode",
    "transcode-inspecting",
    "caracal-writeback",
    "extract-events",
    "extract-from-data",
    "extract-keep-dirs",
    "extract-conflicts",
    "observe-id-species-after-scan",
];

/// What the command line asks for at launch.
pub struct Launch {
    /// A Serval program for this launch only (not remembered).
    pub serval: Option<PathBuf>,
    /// Light or dark was given on the command line, so the setting does not apply.
    pub appearance_given: bool,
    /// A folder to open in 标签读取, or a table to open in 独立捕获.
    pub open: Option<PathBuf>,
    /// Start the run as soon as Serval is found.
    pub run: bool,
}

pub struct Waxbill {
    pub(crate) screen: ScreenId,
    pub(crate) observe: Entity<ObserveForm>,
    capture: Entity<CaptureForm>,
    extract: Entity<ExtractForm>,
    /// Screens that are only paths, checkboxes and choices.
    simple: HashMap<ScreenId, Entity<SimpleForm>>,
    translate: Entity<TranslateForm>,
    pub(crate) conversion: crate::transcode_screen::Conversion,
    redaction: Entity<crate::redaction_screen::Redaction>,
    pub(crate) progress: Entity<crate::progress::Progress>,
    browse: Entity<crate::browse::Browse>,
    update: Entity<UpdateForm>,
    backups: Entity<crate::screens::backups::Backups>,
    pub(crate) handoff: Option<crate::writeback_screen::Page>,
    /// The choice in the conflicts dialog: skip, replace or rename (questions.md §3).
    pub(crate) conflict_choice: usize,
    /// The identified-species question while it is open: the checked species (questions.md §4).
    pub(crate) id_species: Option<std::collections::BTreeSet<String>>,
    pub(crate) serval: ServalStatus,
    /// The last run of each screen; at most one is running (shell.md §2).
    pub(crate) runs: HashMap<ScreenId, Run>,
    /// The cancel question for the current screen's paused run, while it is open.
    pub(crate) cancel_ask: Option<crate::run_dialogs::CancelAsk>,
    /// The window was asked to close while a command runs.
    pub(crate) close_asked: bool,
    /// 停止并退出 was chosen: quit once the run has stopped.
    pub(crate) quit_when_stopped: bool,
    /// Where the page and the sidebar are scrolled, for their scrollbars.
    page_scroll: ScrollHandle,
    nav_scroll: ScrollHandle,
    more_tools_open: bool,
    copied_command: Option<String>,
    copy_seq: u64,
    next_run_id: u64,
    pub(crate) help: crate::help::HelpState,
    focus: FocusHandle,
    pub(crate) icon: Arc<Image>,
}

impl Waxbill {
    pub fn new(
        design_state: Option<&str>,
        launch: Launch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::log::line(format!(
            "Waxbill {} started ({} {})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
        let observe = cx.new(|cx| ObserveForm::new(window, cx));
        let capture = cx.new(|cx| CaptureForm::new(window, cx));
        let extract = cx.new(|cx| ExtractForm::new(window, cx));
        let translate = cx.new(|cx| TranslateForm::new(window, cx));
        let browse = cx.new(|cx| crate::browse::Browse::new(window, cx));
        cx.subscribe_in(
            &browse,
            window,
            |this: &mut Self, _, event: &crate::browse::BrowseEvent, window, cx| match event {
                crate::browse::BrowseEvent::ApplyTable(path) => {
                    let path = path.to_string_lossy().into_owned();
                    this.update
                        .update(cx, |form, cx| form.apply_table(path, window, cx));
                    this.go(ScreenId::XmpUpdate, cx);
                }
                crate::browse::BrowseEvent::Extract {
                    csv,
                    species,
                    ratings,
                } => {
                    let (csv, species, ratings) = (
                        csv.to_string_lossy().into_owned(),
                        species.clone(),
                        ratings.clone(),
                    );
                    this.extract.update(cx, |form, cx| {
                        form.set_selection(csv, species, ratings, window, cx)
                    });
                    this.go(ScreenId::Extract, cx);
                }
            },
        )
        .detach();
        let update = cx.new(|cx| UpdateForm::new(window, cx));
        let simple: HashMap<ScreenId, Entity<SimpleForm>> = [
            (ScreenId::XmpInit, &simple::XMP_INIT),
            (ScreenId::Rename, &simple::RENAME),
            (ScreenId::Align, &simple::ALIGN),
            (ScreenId::XmpCopy, &simple::XMP_COPY),
            (ScreenId::XmpRemove, &simple::XMP_REMOVE),
            (ScreenId::XmpSync, &simple::XMP_SYNC),
        ]
        .into_iter()
        .map(|(id, spec)| (id, cx.new(|cx| SimpleForm::new(spec, window, cx))))
        .collect();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self::listen_for_edits(window, cx);
        let icon = Arc::new(Image::from_bytes(ImageFormat::Png, APP_ICON.to_vec()));
        let mut app = Waxbill {
            handoff: None,
            screen: ScreenId::Observe,
            observe,
            capture,
            extract,
            simple,
            translate,
            browse,
            conversion: Default::default(),
            redaction: cx.new(|cx| crate::redaction_screen::Redaction::new(window, cx)),
            progress: cx.new(|_| Default::default()),
            update,
            backups: cx.new(|cx| crate::screens::backups::Backups::new(window, cx)),
            conflict_choice: 0,
            id_species: None,
            serval: ServalStatus::Checking,
            runs: HashMap::new(),
            cancel_ask: None,
            close_asked: false,
            quit_when_stopped: false,
            page_scroll: ScrollHandle::new(),
            nav_scroll: ScrollHandle::new(),
            more_tools_open: false,
            copied_command: None,
            copy_seq: 0,
            next_run_id: 0,
            help: Default::default(),
            focus,
            icon,
        };
        // Closing the window while a command runs asks first (Windows and macOS close through the system; the
        // Linux title bar button calls `should_close` itself).
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |this, cx| this.should_close(cx))
                .unwrap_or(true)
        });
        if design_state.is_none() && !launch.appearance_given {
            app.apply_appearance(window, cx);
            cx.observe_window_appearance(window, |this, window, cx| {
                this.apply_appearance(window, cx)
            })
            .detach();
        }
        let example_serval = |version: &str, program: &str| ServalStatus::Ready {
            program: PathBuf::from(program),
            version: version.into(),
        };
        match design_state {
            Some("xmp-backups") => {
                app.screen = ScreenId::XmpBackups;
                app.serval = example_serval("0.8.3", "serval");
                app.backups.update(cx, |form, cx| form.example(window, cx));
            }
            Some("xmp-init") => {
                app.screen = ScreenId::XmpInit;
                app.serval = example_serval("0.8.3", "serval");
                let path = launch
                    .open
                    .unwrap_or_else(|| PathBuf::from("/data/2024_spring"));
                app.simple[&ScreenId::XmpInit].update(cx, |form, cx| {
                    form.set_path("dir", path.to_string_lossy().into_owned(), window, cx);
                });
            }
            Some("caracal-writeback") => {
                app.screen = ScreenId::XmpUpdate;
                app.handoff = Some(crate::writeback_screen::Page::example());
                app.serval = example_serval("0.8.3-rc.2", "serval");
            }
            Some("transcode-inspecting") => {
                app.screen = ScreenId::Transcode;
                app.conversion = crate::transcode_screen::Conversion::inspection_example();
            }
            Some("transcode") => {
                app.screen = ScreenId::Transcode;
                app.conversion.source = launch.open;
            }
            Some("media-redaction") => {
                app.screen = ScreenId::Redaction;
                if let Some(sample) = launch.open {
                    app.redaction
                        .update(cx, |view, cx| view.example(sample, cx));
                }
            }
            Some(state @ ("volunteer-progress" | "extract-events")) => {
                let path = launch.open.unwrap_or_else(|| {
                    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("Design/examples/events_species.csv")
                });
                let file = path.to_string_lossy().into_owned();
                app.serval = example_serval("0.8.2", "serval");
                if state == "volunteer-progress" {
                    app.screen = ScreenId::Progress;
                    app.progress.update(cx, |form, cx| form.example(&path, cx));
                } else {
                    app.screen = ScreenId::Extract;
                    app.extract
                        .update(cx, |form, cx| form.set_event_example(file, window, cx));
                }
            }
            Some("first-run") => app.serval = ServalStatus::Missing,
            Some(state @ ("extract-from-data" | "extract-keep-dirs" | "extract-conflicts")) => {
                app.serval = example_serval("0.8.0", "serval");
                app.screen = ScreenId::Extract;
                app.extract
                    .update(cx, |form, cx| form.set_example(window, cx));
                if state == "extract-conflicts" {
                    app.runs.insert(ScreenId::Extract, Run::example_conflicts());
                }
            }
            Some("observe-id-species-after-scan") => {
                app.serval = example_serval("0.8.0", "serval");
                app.observe.update(cx, |form, cx| {
                    form.set_example(
                        "/data/2024_spring",
                        FolderCount {
                            images: 12_480,
                            videos: 1_302,
                            sidecars: 0,
                        },
                        window,
                        cx,
                    )
                });
                app.runs
                    .insert(ScreenId::Observe, Run::example_unresolved());
                app.ask_id_species(cx);
            }
            Some("capture-ready") => {
                app.serval = example_serval("0.8.0", "serval");
                app.screen = ScreenId::Capture;
                app.capture
                    .update(cx, |form, cx| form.set_example(window, cx));
            }
            Some("settings-ready") => {
                app.serval = example_serval("0.8.0", "C:\\Program Files\\Serval\\serval.exe");
                app.screen = ScreenId::Settings;
            }
            Some("settings-unsupported") => {
                app.serval = ServalStatus::Unsupported {
                    program: PathBuf::from("/usr/local/bin/serval"),
                    version: "0.6.7".into(),
                };
                app.screen = ScreenId::Settings;
            }
            Some("observe-ready" | "dark-observe-ready") => {
                app.serval = example_serval("0.8.0", "serval");
                app.observe.update(cx, |form, cx| {
                    form.set_example(
                        "/data/2024_spring",
                        FolderCount {
                            images: 12_480,
                            videos: 1_302,
                            sidecars: 0,
                        },
                        window,
                        cx,
                    )
                });
            }
            _ => {
                app.observe.update(cx, |form, cx| form.restore(window, cx));
                app.capture.update(cx, |form, cx| form.restore(window, cx));
                app.extract.update(cx, |form, cx| form.restore(window, cx));
                app.translate
                    .update(cx, |form, cx| form.restore(window, cx));
                app.update.update(cx, |form, cx| form.restore(window, cx));
                for form in app.simple.values() {
                    form.update(cx, |form, cx| form.restore(window, cx));
                }
                if let Some(screen) = cx
                    .default_global::<Settings>()
                    .value("screen")
                    .and_then(ScreenId::from_key)
                {
                    app.screen = screen;
                }
                if let Some(path) = &launch.open {
                    let text = path.to_string_lossy().to_string();
                    if path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
                    {
                        app.screen = ScreenId::Capture;
                        app.capture
                            .update(cx, |form, cx| form.set_csv(text, window, cx));
                    } else {
                        app.observe
                            .update(cx, |form, cx| form.set_input(text, window, cx));
                    }
                }
                let program = launch
                    .serval
                    .or_else(|| cx.default_global::<Settings>().serval.clone());
                app.detect_serval(program, launch.run, cx);
            }
        }
        // A design state's example run belongs to the example form.
        if design_state.is_some()
            && let Some(form) = app.form()
        {
            let command = crate::screens::display_command(&form.plan(cx).args);
            for run in app.runs.values_mut() {
                run.form_command = command.clone();
            }
        }
        app
    }

    fn detect_serval(&mut self, program: Option<PathBuf>, run: bool, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let (status, event_extract, list_input, gps, incremental_init, writeback) = cx
                .background_executor()
                .spawn(async move {
                    let status = serval::find(program);
                    let help = |args: &[&str]| {
                        status
                            .program()
                            .and_then(|program| {
                                crate::runner::background_command(program)
                                    .args(args)
                                    .output()
                                    .ok()
                            })
                            .filter(|o| o.status.success())
                            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                            .unwrap_or_default()
                    };
                    let has = |help: &str, flag: &str| help.split_whitespace().any(|s| s == flag);
                    let events = has(&help(&["extract", "--help"]), "--unit");
                    let observe = help(&["observe", "--help"]);
                    let init = help(&["xmp", "init", "--help"]);
                    let set = help(&["xmp", "set", "--help"]);
                    (
                        status,
                        events,
                        has(&observe, "--files-from"),
                        has(&observe, "--gps"),
                        has(&init, "--info"),
                        has(&set, "--backup") && has(&set, "--progress"),
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                cx.set_global(crate::serval::ServalProgram {
                    path: status.program().map(Into::into),
                    writeback,
                });
                crate::log::line(format!("Serval: {status:?}"));
                this.simple[&ScreenId::XmpInit].update(cx, |form, cx| {
                    form.supports_incremental_init = incremental_init;
                    cx.notify();
                });
                this.extract.update(cx, |form, cx| {
                    form.supports_events = event_extract;
                    cx.notify();
                });
                this.observe.update(cx, |form, cx| {
                    form.supports_files_from = list_input;
                    form.supports_gps = gps;
                    cx.notify();
                });
                this.progress.update(cx, |form, cx| {
                    form.set_program(status.program(), list_input, cx)
                });
                this.serval = status;
                // The write preview needs Serval.
                this.update.update(cx, |form, cx| form.recheck(cx));
                this.backups.update(cx, |form, cx| form.refresh(cx));
                cx.notify();
            });
            if run {
                // Wait for the folder count, which the plan needs.
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                let _ = this.update(cx, |this, cx| this.run_or_stop(cx));
            }
        })
        .detach();
    }

    /// Light, dark, or the system's appearance, from Settings.
    fn apply_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = match cx.default_global::<Settings>().appearance {
            Appearance::Light => ThemeMode::Light,
            Appearance::Dark => ThemeMode::Dark,
            Appearance::System => ThemeMode::from(window.appearance()),
        };
        theme::set_mode(mode, cx);
    }

    pub(crate) fn set_appearance(
        &mut self,
        appearance: Appearance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        Settings::update(cx, |settings| settings.appearance = appearance);
        self.apply_appearance(window, cx);
    }

    pub(crate) fn set_language(
        &mut self,
        language: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::i18n::set_language(language);
        Settings::update(cx, |settings| settings.language = language);
        window.refresh();
        cx.notify();
    }

    /// Choose the Serval program; it is checked and remembered (settings.md §1).
    pub(crate) fn choose_serval(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(program) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.serval = ServalStatus::Checking;
                Settings::update(cx, |settings| settings.serval = Some(program.clone()));
                this.detect_serval(Some(program), false, cx);
            });
        })
        .detach();
    }

    pub(crate) fn tools_busy(&self, cx: &App) -> bool {
        self.conversion.stop.is_some()
            || self.progress.read(cx).busy
            || self.redaction.read(cx).stop.is_some()
    }
    pub(crate) fn page_top(&self) {
        self.page_scroll.set_offset(point(px(0.), px(0.)));
    }
    /// Show a screen; it is also where the next launch opens.
    pub(crate) fn go(&mut self, screen: ScreenId, cx: &mut Context<Self>) {
        if self.conversion.stop.is_some() {
            return;
        }
        if screen != ScreenId::Transcode {
            self.conversion.approved = false;
        }
        if let Some(page) = &self.handoff {
            if page.writing() {
                return;
            }
            if let Some(page) = self.handoff.take() {
                let _ = page.answer.send(crate::writeback::Decision::Cancel);
            }
            self.page_top();
        }
        // Each screen opens at its top (its results, if any), not where the last screen was scrolled to.
        if self.screen != screen {
            self.page_scroll.set_offset(point(px(0.), px(0.)));
        }
        self.screen = screen;
        self.load_serval_help(cx);
        Settings::update(cx, |settings| {
            settings.set_value("screen", format!("{screen:?}"))
        });
        cx.notify();
    }

    pub(crate) fn running_screen(&self) -> Option<ScreenId> {
        self.runs
            .iter()
            .find(|(_, run)| run.is_running())
            .map(|(id, _)| *id)
    }

    /// A question about a run is open (cancel, close): nothing starts or stops until it is answered.
    pub(crate) fn run_question_open(&self) -> bool {
        self.cancel_ask.is_some() || self.close_asked
    }

    /// Run bar button and Ctrl+Enter: run the current screen's command, or stop it while it runs.
    fn run_or_stop(&mut self, cx: &mut Context<Self>) {
        if self.handoff.is_some() || self.run_question_open() {
            return;
        }
        if self.running_screen() == Some(self.screen) {
            self.stop(cx);
            return;
        }
        // After a successful preview, the button runs the same command for real.
        let for_real = self.runs.get(&self.screen).is_some_and(|run| {
            run.outcome == Outcome::Finished
                && run.is_preview()
                && self.form().is_some_and(|form| {
                    crate::screens::display_command(&form.plan(cx).args) == run.form_command
                })
        });
        self.start_run_with(&[], if for_real { &["--dryrun"] } else { &[] }, cx);
    }

    /// Run again after a decision (the conflicts dialog).
    pub(crate) fn start_decided_run(&mut self, extra: &[&str], cx: &mut Context<Self>) {
        // The decision is about the command that asked; a form changed since gets the Ready bar instead.
        let asked = self
            .runs
            .get(&self.screen)
            .map(|run| run.form_command.clone());
        let now = self
            .form()
            .map(|form| crate::screens::display_command(&form.plan(cx).args));
        if self.run_question_open() || asked != now {
            return;
        }
        let last = self
            .runs
            .remove(&self.screen)
            .filter(|run| run.outcome != Outcome::Finished)
            .map(|run| (run.form_command, run.args));
        self.start_run_after(last, extra, &[], cx);
    }

    /// Start the current screen's command with `extra` arguments added and `without` ones left out (`--dryrun` when
    /// a preview is run for real).
    fn start_run_with(&mut self, extra: &[&str], without: &[&str], cx: &mut Context<Self>) {
        let last = self
            .runs
            .get(&self.screen)
            .filter(|run| run.outcome != Outcome::Finished)
            .map(|run| (run.form_command.clone(), run.args.clone()));
        self.start_run_after(last, extra, without, cx);
    }

    /// Start after `last`, the screen's previous run (its form command and arguments) unless it finished: continuing,
    /// retrying or answering repeats its arguments while the form is unchanged (a run for real stays for real, an
    /// answer stays given); otherwise the form's. `extra` (an answer such as `--on-existing skip`) replaces an earlier
    /// answer to the same question.
    pub(crate) fn start_run_after(
        &mut self,
        last: Option<(String, Vec<String>)>,
        extra: &[&str],
        without: &[&str],
        cx: &mut Context<Self>,
    ) {
        if self.running_screen().is_some() {
            return;
        }
        let (Some(form), Some(program)) = (self.form(), self.serval.program().map(PathBuf::from))
        else {
            return;
        };
        let plan = form.plan(cx);
        if plan.ready.is_err() {
            return;
        }
        form.remember(cx);
        let form_command = crate::screens::display_command(&plan.args);
        let args = run_args(last, &form_command, &plan.args, extra, without);
        let command = crate::screens::display_command(&args);
        let screen = self.screen;
        // Before Serval starts, which may create the folder at once. Continuing a paused run keeps the folder the
        // first run created.
        let created_output = self
            .runs
            .get(&screen)
            .filter(|last| last.outcome == Outcome::Stopped && last.form_command == form_command)
            .and_then(|last| last.created_output.clone())
            .or_else(|| crate::run_dialogs::created_output(&plan.args));
        // Output directories might not exist yet. Never rebase CSV-relative extraction
        // or XMP writes on a different directory if the source has disappeared.
        let cwd = match &form {
            Form::Observe(_) | Form::Simple(_) | Form::Capture(_) | Form::Translate(_) => plan
                .cwd
                .ancestors()
                .find(|dir| dir.is_dir())
                .unwrap_or(&plan.cwd),
            _ => &plan.cwd,
        };
        let mut run = match Running::start(&program, &args, cwd) {
            Ok(process) => Run::new(command, process),
            Err(err) => Run::failed_to_start(command, format!("{}: {err}", program.display())),
        };
        run.form_command = form_command;
        run.args = args;
        // XMP copy takes the destination as its second positional argument.
        run.output_dir = if screen == ScreenId::XmpCopy {
            plan.args.last()
        } else {
            plan.args
                .windows(2)
                .find(|pair| pair[0] == "-o")
                .map(|pair| &pair[1])
        }
        .map(PathBuf::from);
        run.created_output = created_output;
        self.next_run_id += 1;
        let id = self.next_run_id;
        run.id = id;
        crate::log::line(format!("Run on {screen:?}: {}", run.command));
        self.runs.insert(screen, run);
        // While it runs, its form cannot be edited, by mouse or keyboard.
        form.set_locked(true, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let running = this
                    .update(cx, |this, cx| {
                        let Some(run) = this.runs.get_mut(&screen).filter(|run| run.id == id)
                        else {
                            return false;
                        };
                        // Redraw at least once a second for the elapsed and remaining time.
                        run.poll();
                        let running = run.is_running();
                        if !running {
                            let failure = if run.outcome == Outcome::Failed {
                                format!(": {}", run.failure())
                            } else {
                                String::new()
                            };
                            crate::log::line(format!(
                                "Run on {screen:?} ended {:?} after {:.1} s, {} warnings{failure}",
                                run.outcome,
                                run.elapsed.as_secs_f64(),
                                run.warnings.len()
                            ));
                        }
                        if !running && screen == ScreenId::Observe && run.unresolved.is_some() {
                            this.ask_id_species(cx);
                        }
                        if !running && this.quit_when_stopped {
                            cx.quit();
                        }
                        // A close asked while it ran has nothing left to ask about: the window stays open.
                        if !running && this.running_screen().is_none() {
                            this.close_asked = false;
                        }
                        if !running && let Some(form) = this.form_of(screen) {
                            form.set_locked(false, cx);
                        }
                        // The results are above the form: show them, rather than leave the page where Run was.
                        if !running && this.screen == screen {
                            this.page_scroll.set_offset(point(px(0.), px(0.)));
                        }
                        cx.notify();
                        running
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(screen) = self.running_screen()
            && let Some(run) = self.runs.get_mut(&screen)
        {
            run.stop();
            cx.notify();
        }
    }

    fn copy_command(&mut self, command: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
        self.copy_seq += 1;
        let seq = self.copy_seq;
        self.copied_command = Some(command);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1600))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.copy_seq == seq {
                    this.copied_command = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The run bar for the current screen: from its run if there is one, else from the form's plan.
    fn bar(&self, form: &Form, cx: &App) -> Bar {
        let plan = form.plan(cx);
        let command = crate::screens::display_command(&plan.args);
        let serval_ready = matches!(self.serval, ServalStatus::Ready { .. });
        let other_running = self.running_screen().is_some_and(|s| s != self.screen);
        let copied =
            !command.is_empty() && self.copied_command.as_deref() == Some(command.as_str());
        let idle = |title: &str, detail: String, enabled: bool| Bar {
            tone: Tone::Idle,
            title: title.to_string(),
            detail,
            progress: None,
            command: command.clone(),
            copied,
            button: t("运行", "Run"),
            shortcut: "secondary-enter",
            enabled,
            secondary: None,
        };
        let ready = |button: &'static str| match (&plan.ready, serval_ready, other_running) {
            (_, false, _) if self.serval == ServalStatus::Missing => (
                false,
                t("选择程序后即可运行", "choose the program to run").to_string(),
            ),
            (_, false, _) => (
                false,
                t(
                    "Serval 版本过旧，请在设置中更换",
                    "Serval is too old; change it in Settings",
                )
                .to_string(),
            ),
            (_, _, true) => (
                false,
                t("其他命令正在运行", "another command is running").to_string(),
            ),
            (Err(missing), _, _) => (false, missing.clone()),
            (Ok(_), _, _) => (true, button.to_string()),
        };
        let run = self.runs.get(&self.screen);
        let Some(run) = run.filter(|run| run.is_running() || run.form_command == command) else {
            return match ready("") {
                (true, _) => idle(
                    t("就绪", "Ready"),
                    plan.ready.clone().unwrap_or_default(),
                    true,
                ),
                (false, why) if !serval_ready => {
                    idle(t("需要 Serval", "Serval needed"), why, false)
                }
                (false, why) => idle(t("未就绪", "Not ready"), why, false),
            };
        };
        let warnings = run.warnings.len() + run.errors.iter().filter(|(_, p)| p.is_some()).count();
        let (tone, title, detail, button) = match run.outcome {
            Outcome::Running => {
                return Bar {
                    tone: Tone::Running,
                    title: if run.stopping() {
                        t("正在暂停…", "Pausing…")
                    } else {
                        t("运行中", "Running")
                    }
                    .to_string(),
                    detail: run.progress_line(),
                    progress: Some(run.fraction()),
                    command: run.command.clone(),
                    copied,
                    button: t("暂停", "Pause"),
                    shortcut: "secondary-.",
                    enabled: !run.stopping(),
                    secondary: None,
                };
            }
            Outcome::Finished if run.is_preview() => (
                Tone::Success,
                t("预览完成", "Preview finished").to_string(),
                t(
                    "未改动任何文件；计划见运行日志",
                    "nothing was changed; the plan is in the run log",
                )
                .to_string(),
                t("按此执行", "Run it for real"),
            ),
            Outcome::Finished if warnings == 0 => (
                Tone::Success,
                t("完成", "Finished").to_string(),
                run.result_sentence(),
                t("再次运行", "Run again"),
            ),
            Outcome::Finished => (
                Tone::Warning,
                match crate::i18n::language() {
                    crate::i18n::Language::Chinese => format!("完成，有 {warnings} 条警告"),
                    crate::i18n::Language::English => format!("Finished with {warnings} warnings"),
                },
                run.result_sentence(),
                t("再次运行", "Run again"),
            ),
            Outcome::NeedsDecision => (
                Tone::Warning,
                t("需要选择", "Decision needed").to_string(),
                t("还没有写入任何文件", "nothing has been written yet").to_string(),
                t("运行", "Run"),
            ),
            Outcome::Failed => (
                Tone::Danger,
                t("失败", "Failed").to_string(),
                crate::run::plain_error(&run.failure())
                    .map(str::to_string)
                    .unwrap_or_else(|| run.failure()),
                t("重新运行", "Run again"),
            ),
            Outcome::Stopped => (
                Tone::Idle,
                t("已暂停", "Paused").to_string(),
                run.progress_line(),
                t("继续", "Continue"),
            ),
        };
        let (enabled, _) = ready(button);
        Bar {
            tone,
            title,
            detail,
            progress: None,
            command: if enabled {
                command
            } else {
                run.command.clone()
            },
            copied,
            button,
            shortcut: "secondary-enter",
            enabled,
            secondary: (run.outcome == Outcome::Stopped).then_some(t("取消", "Cancel")),
        }
    }

    fn form(&self) -> Option<Form> {
        if self.handoff.is_some() {
            return None;
        }
        self.form_of(self.screen)
    }

    pub(crate) fn form_of(&self, screen: ScreenId) -> Option<Form> {
        match screen {
            ScreenId::Observe => Some(Form::Observe(self.observe.clone())),
            ScreenId::Capture => Some(Form::Capture(self.capture.clone())),
            ScreenId::Extract => Some(Form::Extract(self.extract.clone())),
            ScreenId::Translate => Some(Form::Translate(self.translate.clone())),
            ScreenId::XmpUpdate => Some(Form::Update(self.update.clone())),
            ScreenId::XmpBackups => Some(Form::Backups(self.backups.clone())),
            id if self.simple.contains_key(&id) => Some(Form::Simple(self.simple[&id].clone())),
            _ => None,
        }
    }

    fn screen_has_help(&self) -> bool {
        self.handoff.is_none()
            && (self.form().is_some()
                || matches!(
                    self.screen,
                    ScreenId::Browse | ScreenId::Progress | ScreenId::Transcode
                ))
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = cx.tokens();
        let (dot, label) = match &self.serval {
            ServalStatus::Checking => (
                tokens.color("subtle-foreground"),
                t("正在查找 Serval…", "Looking for Serval…").to_string(),
            ),
            ServalStatus::Ready { version, .. } => {
                (tokens.color("success"), format!("Serval {version}"))
            }
            ServalStatus::Unsupported { version, .. } => (
                tokens.color("danger"),
                format!("Serval {version} · {}", t("版本过旧", "too old")),
            ),
            ServalStatus::Missing => (
                tokens.color("danger"),
                t("未找到 Serval", "Serval not found").to_string(),
            ),
        };
        let has_help = self.screen_has_help();
        TitleBar::new()
            .h(tokens.px("titlebar-h"))
            .on_close_window(cx.listener(|this, _, window, cx| {
                if this.should_close(cx) {
                    window.remove_window();
                }
            }))
            .child(
                h_flex()
                    .w_full()
                    .pr(tokens.px("space-2"))
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap(tokens.px("space-2"))
                            .child(crate::ui::brand_badge(self.icon.clone(), px(28.), cx))
                            .child(
                                div()
                                    .text_size(tokens.px("text-lg"))
                                    .font_semibold()
                                    .child("Waxbill"),
                            ),
                    )
                    .child(
                        h_flex()
                            // On Windows the title bar is a drag area; occluding it here lets clicks reach the pill and
                            // utility icons instead of grabbing the window.
                            .id("title-actions")
                            .occlude()
                            .items_center()
                            .gap(tokens.px("space-1"))
                            .child(
                                h_flex()
                                    .id("serval-pill")
                                    .h(px(28.))
                                    .items_center()
                                    .gap(tokens.px("space-2"))
                                    .px(tokens.px("space-3"))
                                    .rounded(tokens.px("radius-sm"))
                                    .bg(cx.theme().muted)
                                    .text_size(tokens.px("text-xs"))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().border))
                                    .child(div().size(px(7.)).rounded_full().bg(dot))
                                    .child(label)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.go(ScreenId::Settings, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(div().mx(px(4.)).w(px(1.)).h(px(14.)).bg(cx.theme().border))
                            .child({
                                let is_dark = cx.theme().mode.is_dark();
                                crate::ui::title_icon_button(
                                    "title-theme",
                                    if is_dark {
                                        IconName::Sun
                                    } else {
                                        IconName::Moon
                                    },
                                    false,
                                    if is_dark {
                                        t("切换到浅色模式", "Switch to light mode")
                                    } else {
                                        t("切换到深色模式", "Switch to dark mode")
                                    },
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.set_appearance(
                                            if is_dark {
                                                Appearance::Light
                                            } else {
                                                Appearance::Dark
                                            },
                                            window,
                                            cx,
                                        );
                                    },
                                ))
                            })
                            .when(has_help, |row| {
                                row.child(
                                    crate::ui::title_icon_button(
                                        "title-help",
                                        IconName::CircleQuestionMark,
                                        self.help.open,
                                        t("帮助 (F1)", "Help (F1)"),
                                        cx,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| this.toggle_help(cx))),
                                )
                            })
                            .child(
                                crate::ui::title_icon_button(
                                    "title-settings",
                                    IconName::Settings,
                                    self.screen == ScreenId::Settings,
                                    t("设置 (Ctrl+,)", "Settings (Ctrl+,)"),
                                    cx,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.go(ScreenId::Settings, cx);
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
    }

    fn sidebar_item(&self, id: ScreenId, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = cx.tokens();
        let active = self.screen == id;
        h_flex()
            .id(SharedString::from(format!("nav-{id:?}")))
            .relative()
            .h(px(34.))
            .px(tokens.px("space-3"))
            .gap(tokens.px("space-3"))
            .rounded(tokens.px("radius-sm"))
            .text_size(tokens.px("text-md"))
            .font_medium()
            .cursor_pointer()
            .when(active, |item| {
                item.bg(cx.theme().sidebar_accent)
                    .text_color(cx.theme().foreground)
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(7.))
                            .w(px(3.))
                            .h(px(20.))
                            .rounded_r_full()
                            .bg(tokens.color("accent")),
                    )
            })
            .when(!active, |item| {
                item.hover(|item| item.bg(cx.theme().sidebar_accent.opacity(0.6)))
            })
            .child(Icon::new(id.icon()).size(px(15.)).text_color(if active {
                cx.theme().foreground
            } else {
                cx.theme().muted_foreground
            }))
            // A long name (English) ends in "…" rather than running past the sidebar.
            .child(div().flex_1().min_w_0().truncate().child(id.label()))
            .when(self.running_screen() == Some(id), |item| {
                item.child(
                    div()
                        .ml_auto()
                        .child(Spinner::new().small().color(tokens.color("primary"))),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.go(id, cx);
                cx.notify();
            }))
    }

    fn render_sidebar(&self, vp: crate::ui::Viewport, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = cx.tokens().clone();
        let mut list = v_flex().gap(px(2.));
        for (idx, (title, items)) in groups().into_iter().enumerate() {
            list = list.child(
                div()
                    .px(tokens.px("space-3"))
                    .pt(if idx == 0 {
                        tokens.px("space-2")
                    } else {
                        tokens.px("space-4")
                    })
                    .pb(tokens.px("space-1"))
                    .text_size(tokens.px("text-xs"))
                    .font_medium()
                    .text_color(cx.theme().muted_foreground)
                    .child(title),
            );
            for id in items {
                list = list.child(self.sidebar_item(*id, cx));
            }
        }
        let maintenance = maintenance_items();
        let maintenance_open = self.more_tools_open || maintenance.contains(&self.screen);
        list = list.child(
            h_flex()
                .id("nav-more-tools")
                .mt(tokens.px("space-3"))
                .px(tokens.px("space-3"))
                .py(tokens.px("space-1"))
                .gap(tokens.px("space-1"))
                .rounded(tokens.px("radius-sm"))
                .cursor_pointer()
                .text_size(tokens.px("text-xs"))
                .text_color(cx.theme().muted_foreground)
                .hover(|d| d.text_color(cx.theme().foreground))
                .child(if maintenance_open { "▾" } else { "▸" })
                .child(t("更多维护工具", "Maintenance tools"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.more_tools_open = !this.more_tools_open;
                    cx.notify();
                })),
        );
        if maintenance_open {
            for id in maintenance {
                list = list.child(self.sidebar_item(*id, cx));
            }
        }
        v_flex()
            .w(vp.sidebar_w)
            .flex_shrink_0()
            .h_full()
            .justify_between()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .border_r_1()
            .border_color(cx.theme().border)
            .child(with_scrollbar(
                div().flex_1().min_h_0(),
                div()
                    .id("nav")
                    .size_full()
                    .overflow_y_scroll()
                    .px(tokens.px("space-2"))
                    .pb(tokens.px("space-3"))
                    .child(list),
                &self.nav_scroll,
                "nav",
            ))
    }

    fn render_results(&self, cx: &mut Context<Self>) -> Option<Div> {
        let run = self.runs.get(&self.screen)?;
        if run.is_running() {
            return None;
        }
        let tokens = cx.tokens().clone();
        let screen = self.screen;
        Some(
            v_flex()
                .gap(tokens.px("space-3"))
                .children(results::banner(run, cx))
                .children(self.render_unresolved_banner(cx))
                .children(results::warning_list(run, cx))
                .children(results::output_list(run, cx))
                .children(self.render_next_steps(cx))
                .child(results::log(
                    run,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(run) = this.runs.get_mut(&screen) {
                            run.log_open = !run.log_open;
                            cx.notify();
                        }
                    }),
                    cx,
                )),
        )
    }

    /// What to do with 标签读取's tags table next: open it in another screen, already filled in (data.md §5). This
    /// is how a table made a minute ago is one click away, now that paths are not remembered across launches.
    fn render_next_steps(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.screen != ScreenId::Observe {
            return None;
        }
        let run = self.runs.get(&self.screen)?;
        let table = run.outputs.iter().map(|o| o.path.clone()).find(|path| {
            path.file_name().is_some_and(|name| {
                let name = name.to_string_lossy();
                name.starts_with("tags_") && name.ends_with(".csv")
            })
        })?;
        let tokens = cx.tokens().clone();
        let step =
            |id: &'static str, label: &'static str, screen: ScreenId, cx: &mut Context<Self>| {
                let table = table.to_string_lossy().into_owned();
                crate::ui::outline_button(id, label, false, cx).on_click(cx.listener(
                    move |this, _, window, cx| {
                        // A screen whose own command is running keeps its form as it is.
                        if this.running_screen() != Some(screen) {
                            let table = table.clone();
                            match screen {
                                ScreenId::Capture => this
                                    .capture
                                    .update(cx, |form, cx| form.set_csv(table, window, cx)),
                                ScreenId::Redaction => this
                                    .redaction
                                    .update(cx, |form, cx| form.set_list(table.into(), cx)),
                                ScreenId::Extract => this
                                    .extract
                                    .update(cx, |form, cx| form.set_csv(table, window, cx)),
                                _ => this
                                    .browse
                                    .update(cx, |browse, cx| browse.set_table(table, window, cx)),
                            }
                        }
                        this.go(screen, cx);
                    },
                ))
            };
        Some(
            h_flex()
                .gap(tokens.px("space-2"))
                .flex_wrap()
                .text_size(tokens.px("text-sm"))
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(t("用这张标签表继续：", "Continue with this tags table:")),
                )
                .child(step(
                    "next-capture",
                    t("独立捕获", "Events"),
                    ScreenId::Capture,
                    cx,
                ))
                .child(step(
                    "next-extract",
                    t("媒体提取", "Copy media"),
                    ScreenId::Extract,
                    cx,
                ))
                .when(
                    run.outcome == Outcome::Finished
                        && !run.args.iter().any(|arg| arg == "-x" || arg == "--xmp"),
                    |row| {
                        row.child(step(
                            "next-redact",
                            t("媒体脱敏", "Media redaction"),
                            ScreenId::Redaction,
                            cx,
                        ))
                    },
                )
                .child(step(
                    "next-browse",
                    t("查看媒体", "View media"),
                    ScreenId::Browse,
                    cx,
                )),
        )
    }

    fn render_heading(&self, summary: &'static str, cx: &mut Context<Self>) -> Div {
        let tokens = cx.tokens();
        v_flex()
            .gap(tokens.px("space-1"))
            .child(
                div()
                    .text_size(tokens.px("text-xl"))
                    .font_semibold()
                    .child(self.screen.label()),
            )
            .child(
                div()
                    .text_size(tokens.px("text-sm"))
                    .text_color(cx.theme().muted_foreground)
                    .child(summary),
            )
    }

    fn render_screen(&self, vp: crate::ui::Viewport, cx: &mut Context<Self>) -> AnyElement {
        let tokens = cx.tokens().clone();
        let form = self.form();

        // Split-workspace screens (currently Media Redaction) own their full-bleed canvas and bottom run bar.
        if self.handoff.is_none() && self.screen.layout() == crate::ui::PageLayout::SplitWorkspace {
            return v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(self.redaction.clone())
                .into_any_element();
        }

        let content = if let Some(page) = &self.handoff {
            self.render_handoff(page, cx)
        } else if self.screen == ScreenId::Transcode {
            v_flex()
                .gap(tokens.px("space-5"))
                .child(self.render_heading(
                    t(
                        "将文件夹及子文件夹中的 AVI 和 MOV 转为 MP4，保留目录结构。",
                        "Convert AVI and MOV files to MP4, keeping the folder structure.",
                    ),
                    cx,
                ))
                .child(self.conversion_form(cx))
        } else if self.screen == ScreenId::Progress {
            v_flex()
                .gap(tokens.px("space-5"))
                .child(self.render_heading(
                    t(
                        "查看任务文件夹中已标注和待标注的媒体。",
                        "Check labeled and pending media in a task folder.",
                    ),
                    cx,
                ))
                .child(self.progress.clone())
        } else if self.screen == ScreenId::Browse {
            // Browse hands the looking to other tools: no run bar of its own (browse.md).
            v_flex()
                .gap(tokens.px("space-5"))
                .child(self.render_heading(
                    t(
                        "打开标签表，按条件筛选后，在 Caracal 或本地文件管理器中查看媒体。",
                        "Open a tags table, filter it, and view the media in Caracal or your file manager.",
                    ),
                    cx,
                ))
                .child(self.browse.clone())
        } else if self.screen == ScreenId::Settings {
            v_flex()
                .gap(tokens.px("space-5"))
                .child(self.render_heading(
                    t(
                        "修改会立即生效并保存。",
                        "Changes apply at once and are saved.",
                    ),
                    cx,
                ))
                .child(self.render_settings(cx))
        } else if self.serval == ServalStatus::Missing && form.is_some() {
            self.render_first_run(cx)
        } else {
            let summary = form.as_ref().map(|form| form.summary(cx)).unwrap_or_else(|| {
                t(
                    "这个界面正在按新设计重建，暂时请在命令行使用。",
                    "This screen is being rebuilt to the new design; use the command line for now.",
                )
            });
            v_flex()
                .gap(tokens.px("space-5"))
                .child(self.render_heading(summary, cx))
                .children(self.render_results(cx))
                .children(form.as_ref().map(|form| {
                    // While its command runs, the form shows what is running and cannot be changed.
                    let locked = self.running_screen() == Some(self.screen);
                    div().relative().child(form.view()).when(locked, |view| {
                        view.opacity(0.6)
                            .child(div().absolute().inset_0().occlude())
                    })
                }))
        };
        let body = with_scrollbar(
            div().flex_1().min_h_0(),
            div()
                .id("screen")
                .size_full()
                .overflow_y_scroll()
                .child(crate::ui::centered_stage(content, vp, cx)),
            &self.page_scroll,
            "page",
        );
        let bar = form.as_ref().map(|form| self.bar(form, cx));
        let max_w = Some(vp.content_max_w);
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(body)
            .when(
                self.handoff.is_none() && self.screen == ScreenId::Transcode,
                |column| column.child(self.conversion_bar(vp, cx)),
            )
            .children(bar.map(|bar| {
                let entity = cx.entity();
                run_bar(
                    bar,
                    max_w,
                    vp.page_pad_x,
                    cx.listener(|this, _, _, cx| this.run_or_stop(cx)),
                    cx.listener(|this, _, _, cx| this.cancel(cx)),
                    move |cmd, _, cx| {
                        entity.update(cx, |this, cx| this.copy_command(cmd, cx));
                    },
                    cx,
                )
            }))
            .into_any_element()
    }
}

impl Render for Waxbill {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = crate::ui::Viewport::from_window(window, cx);
        let dialog = self
            .render_close(cx)
            .or_else(|| self.render_cancel(cx))
            .or_else(|| self.render_conflicts(cx))
            .or_else(|| self.render_id_species(cx));
        v_flex()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &RunCommand, _, cx| this.run_or_stop(cx)))
            .on_action(cx.listener(|this, _: &StopCommand, _, cx| this.stop(cx)))
            .on_action(cx.listener(|this, _: &ToggleHelp, _, cx| this.toggle_help(cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                this.go(ScreenId::Settings, cx);
                cx.notify();
            }))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_title_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.render_sidebar(vp, cx))
                    .child(self.render_screen(vp, cx))
                    .children(self.render_help(cx)),
            )
            .children(dialog)
    }
}

/// The arguments of a run: the last run's (`last`: its form command and arguments) while the form still says
/// `form_command`, else the form's; without `without`; with `extra`, an answer such as `--on-existing skip`, in place
/// of an earlier answer to the same question.
fn run_args(
    last: Option<(String, Vec<String>)>,
    form_command: &str,
    form_args: &[String],
    extra: &[&str],
    without: &[&str],
) -> Vec<String> {
    let mut args = last
        .filter(|(command, args)| command == form_command && !args.is_empty())
        .map(|(_, args)| args)
        .unwrap_or_else(|| form_args.to_vec());
    args.retain(|arg| !without.contains(&arg.as_str()));
    for answer in extra.chunks(2) {
        if let Some(i) = args.iter().position(|a| a == answer[0]) {
            args.drain(i..(i + answer.len()).min(args.len()));
        }
    }
    args.extend(extra.iter().map(|arg| arg.to_string()));
    args
}

#[cfg(test)]
mod tests {
    use super::run_args;

    #[test]
    fn a_run_for_real_stays_for_real_when_continued_or_answered() {
        let form: Vec<String> = ["align", "--dryrun", "/json"].map(String::from).to_vec();
        let command = crate::screens::display_command(&form);
        let real = run_args(None, &command, &form, &[], &["--dryrun"]);
        assert_eq!(real.join(" "), "align /json");
        // Continued after a pause, then a conflict answered twice.
        let continued = run_args(Some((command.clone(), real)), &command, &form, &[], &[]);
        let answered = run_args(
            Some((command.clone(), continued)),
            &command,
            &form,
            &["--on-existing", "skip"],
            &[],
        );
        let again = run_args(
            Some((command.clone(), answered)),
            &command,
            &form,
            &["--on-existing", "replace"],
            &[],
        );
        assert_eq!(again.join(" "), "align /json --on-existing replace");
    }
}

#[cfg(test)]
mod startup_tests {
    #[gpui_kit::test]
    fn register_application_shortcuts(cx: &mut gpui_kit::TestAppContext) {
        cx.update(super::bind_keys);
    }
}
