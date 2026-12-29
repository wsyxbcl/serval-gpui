//! The screens in the sidebar (Design/spec/shell.md §2) and what every command screen provides to the shell.

pub mod backups;
pub mod capture;
pub mod extract;
pub mod form;
pub mod observe;
pub mod simple;
pub mod translate;
pub mod update;

use crate::i18n::t;
use gpui_kit::assets::IconName;
use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScreenId {
    Rename,
    Align,
    XmpInit,
    Browse,
    Progress,
    Redaction,
    Transcode,
    Observe,
    Capture,
    Translate,
    XmpUpdate,
    XmpSync,
    Extract,
    XmpCopy,
    XmpBackups,
    XmpRemove,
    Settings,
}

/// Primary sidebar groups (no artificial step numbers or emoji). Settings sits at the bottom.
pub fn groups() -> [(&'static str, &'static [ScreenId]); 3] {
    use ScreenId::*;
    [
        (t("数据准备", "Prepare"), &[XmpInit, Rename, Align]),
        (
            t("标签与核查", "Tags & review"),
            &[Observe, Progress, Browse, XmpUpdate],
        ),
        (
            t("统计与交付", "Analysis & export"),
            &[Capture, Extract, Redaction],
        ),
    ]
}

/// Lower-frequency maintenance tools tucked behind a collapsible disclosure in the sidebar.
pub fn maintenance_items() -> &'static [ScreenId] {
    use ScreenId::*;
    &[
        Transcode, XmpSync, Translate, XmpCopy, XmpBackups, XmpRemove,
    ]
}

impl ScreenId {
    const ALL: [ScreenId; 17] = [
        ScreenId::Rename,
        ScreenId::Align,
        ScreenId::XmpInit,
        ScreenId::Browse,
        ScreenId::Progress,
        ScreenId::Redaction,
        ScreenId::Transcode,
        ScreenId::Observe,
        ScreenId::Capture,
        ScreenId::Translate,
        ScreenId::XmpUpdate,
        ScreenId::XmpSync,
        ScreenId::Extract,
        ScreenId::XmpCopy,
        ScreenId::XmpBackups,
        ScreenId::XmpRemove,
        ScreenId::Settings,
    ];

    /// The screen saved as `screen=<name>` in the settings.
    pub fn from_key(key: &str) -> Option<ScreenId> {
        Self::ALL.into_iter().find(|id| format!("{id:?}") == key)
    }

    pub fn label(self) -> &'static str {
        use ScreenId::*;
        match self {
            Rename => t("重命名", "Rename"),
            Align => t("路径对齐", "Align paths"),
            XmpInit => t("XMP 初始化", "Initialise XMP"),
            Transcode => t("媒体转码", "Convert media"),
            Redaction => t("媒体脱敏", "Media redaction"),
            Progress => t("标注进度", "Labeling progress"),
            Browse => t("查看媒体", "View media"),
            Observe => t("标签读取", "Read tags"),
            Capture => t("独立捕获", "Events"),
            Translate => t("物种名替换", "Translate species"),
            XmpUpdate => t("XMP 更新", "Update XMP"),
            XmpSync => t("元数据同步", "Sync metadata"),
            Extract => t("媒体提取", "Copy media"),
            XmpCopy => t("XMP 导出", "Export XMP"),
            XmpBackups => t("XMP 备份", "XMP backups"),
            XmpRemove => t("XMP 删除", "Remove XMP"),
            Settings => t("设置", "Settings"),
        }
    }

    pub fn icon(self) -> IconName {
        use ScreenId::*;
        match self {
            Rename => IconName::Pencil,
            Align => IconName::ArrowRightLeft,
            XmpInit => IconName::Plus,
            Transcode => IconName::ArrowRightLeft,
            Redaction => IconName::EyeOff,
            Progress => IconName::CircleCheck,
            Browse => IconName::LayoutGrid,
            Observe => IconName::ScanSearch,
            Capture => IconName::Timer,
            Translate => IconName::Languages,
            XmpUpdate => IconName::RefreshCw,
            XmpSync => IconName::ArrowLeftRight,
            Extract => IconName::Download,
            XmpCopy => IconName::Copy,
            XmpBackups => IconName::ArchiveRestore,
            XmpRemove => IconName::Trash,
            Settings => IconName::Settings,
        }
    }

    pub fn layout(self) -> crate::ui::PageLayout {
        match self {
            ScreenId::Redaction => crate::ui::PageLayout::SplitWorkspace,
            _ => crate::ui::PageLayout::CenteredForm,
        }
    }
}

/// What a command screen would run now: Serval's arguments, and either what the run will do (ready) or the first
/// thing still missing.
pub struct Plan {
    pub args: Vec<String>,
    /// Working directory. For generated output folders the launcher finds the nearest existing parent.
    pub cwd: std::path::PathBuf,
    pub ready: Result<String, String>,
}

/// A command screen's form, as the shell sees it.
#[derive(Clone)]
pub enum Form {
    Backups(Entity<backups::Backups>),
    Observe(Entity<observe::ObserveForm>),
    Capture(Entity<capture::CaptureForm>),
    Extract(Entity<extract::ExtractForm>),
    Simple(Entity<simple::SimpleForm>),
    Translate(Entity<translate::TranslateForm>),
    Update(Entity<update::UpdateForm>),
}

impl Form {
    pub fn summary(&self, cx: &App) -> &'static str {
        match self {
            Form::Backups(_) => t(
                "按批次清理备份，或将整份 XMP 恢复到写入前的状态。",
                "Clean up backups by batch or restore complete XMP sidecars to their previous state.",
            ),
            Form::Simple(form) => form.read(cx).summary(),
            Form::Translate(_) => t(
                "按物种名录变更物种名称（例如中文名、学名）。",
                "Changes species names by a species list (e.g. to Chinese or scientific names).",
            ),
            Form::Update(_) => t(
                "按表格修改 XMP 中的标签：按 xmp_update 列修改，或整表写入。",
                "Changes the tags in the XMP files from a table: by the xmp_update column, or the whole table.",
            ),
            Form::Observe(_) => t(
                "读取照片和视频中的标签，生成标签表（tags.csv）和物种统计。",
                "Reads species, individual and other tags from photos and videos into tags.csv and species counts.",
            ),
            Form::Extract(_) => t(
                "按标签筛选，把照片、视频和 XMP 一起复制到新文件夹。",
                "Copies the photos and videos you choose by tag, with their XMP, into a new folder.",
            ),
            Form::Capture(_) => t(
                "按时间间隔合并连续拍到的记录，统计每个布设、每个物种的独立捕获次数。",
                "Merges records close in time into independent captures and counts them per deployment and species.",
            ),
        }
    }

    pub fn plan(&self, cx: &App) -> Plan {
        match self {
            Form::Backups(form) => form.read(cx).plan(cx),
            Form::Observe(form) => form.read(cx).plan(cx),
            Form::Capture(form) => form.read(cx).plan(cx),
            Form::Extract(form) => form.read(cx).plan(cx),
            Form::Simple(form) => form.read(cx).plan(cx),
            Form::Translate(form) => form.read(cx).plan(cx),
            Form::Update(form) => form.read(cx).plan(cx),
        }
    }

    /// Remember the form's values for the next launch (shell.md §3).
    pub fn remember(&self, cx: &mut App) {
        let (command, values) = match self {
            Form::Backups(_) => return,
            Form::Observe(form) => ("observe", form.read(cx).values(cx)),
            Form::Capture(form) => ("capture", form.read(cx).values(cx)),
            Form::Extract(form) => ("extract", form.read(cx).values(cx)),
            Form::Simple(form) => (form.read(cx).key(), form.read(cx).values(cx)),
            Form::Translate(form) => ("translate", form.read(cx).values(cx)),
            Form::Update(form) => ("xmp_update", form.read(cx).values(cx)),
        };
        crate::settings::Settings::update(cx, |settings| {
            for (field, value) in values {
                settings.set_form_value(command, field, value);
            }
        });
    }

    /// While its command runs, the form cannot be edited.
    pub fn set_locked(&self, locked: bool, cx: &mut App) {
        macro_rules! lock {
            ($form:expr) => {
                $form.update(cx, |form, cx| {
                    form.locked = locked;
                    cx.notify();
                })
            };
        }
        match self {
            Form::Backups(form) => form.update(cx, |form, cx| {
                form.locked = locked;
                if !locked {
                    form.refresh(cx);
                }
                cx.notify();
            }),
            Form::Observe(form) => form.update(cx, |form, cx| form.set_locked(locked, cx)),
            Form::Capture(form) => lock!(form),
            Form::Extract(form) => form.update(cx, |form, cx| form.set_locked(locked, cx)),
            Form::Simple(form) => form.update(cx, |form, cx| form.set_locked(locked, cx)),
            Form::Translate(form) => lock!(form),
            Form::Update(form) => lock!(form),
        }
    }

    pub fn view(&self) -> AnyView {
        match self {
            Form::Backups(form) => form.clone().into(),
            Form::Observe(form) => form.clone().into(),
            Form::Capture(form) => form.clone().into(),
            Form::Extract(form) => form.clone().into(),
            Form::Simple(form) => form.clone().into(),
            Form::Translate(form) => form.clone().into(),
            Form::Update(form) => form.clone().into(),
        }
    }
}

/// A command line as a person would type it, quoted so that pasting it into a shell passes the same arguments:
/// anything but plain characters is quoted, never in a way the shell expands.
pub fn display_command(args: &[String]) -> String {
    std::iter::once("serval".to_string())
        .chain(args.iter().map(|arg| quote(arg)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// One argument. Elsewhere a POSIX shell: single quotes, in which nothing is special. On Windows double quotes, which
/// cmd and PowerShell both read, unless the argument has what either expands or ends there (`$`, `` ` ``, `%`,
/// quotes, PowerShell's curly quotes too): then PowerShell's single quotes, the default shell's.
fn quote(arg: &str) -> String {
    let plain =
        |c: char| c.is_alphanumeric() || "-_./:=+".contains(c) || (cfg!(windows) && c == '\\');
    if !arg.is_empty() && arg.chars().all(plain) {
        return arg.to_string();
    }
    if !cfg!(windows) {
        return format!("'{}'", arg.replace('\'', r"'\''"));
    }
    const SINGLE: [char; 5] = ['\'', '\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'];
    // A backslash before the closing double quote would escape it.
    if !arg.contains(['$', '`', '%', '"', '\u{201C}', '\u{201D}', '\u{201E}'])
        && !arg.contains(SINGLE)
        && !arg.ends_with('\\')
    {
        return format!("\"{arg}\"");
    }
    let mut quoted = String::from("'");
    for c in arg.chars() {
        quoted.push(c);
        if SINGLE.contains(&c) {
            quoted.push(c);
        }
    }
    quoted.push('\'');
    quoted
}

#[cfg(test)]
mod tests {
    use super::display_command;

    #[cfg(unix)]
    #[test]
    fn a_copied_command_gives_the_shell_the_same_arguments() {
        let args: Vec<String> = [
            "/data/$(printf WRONG)",
            "it's `here`; & there",
            "地青 DQ6061",
            "",
            "-o",
        ]
        .map(String::from)
        .to_vec();
        let command = display_command(&args);
        let words = command.strip_prefix("serval ").unwrap();
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("printf '%s\\n' {words}"))
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            args.join("\n") + "\n"
        );
    }
}
