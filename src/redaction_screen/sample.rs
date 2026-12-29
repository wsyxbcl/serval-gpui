use super::*;
use std::path::Path;

pub(super) enum SampleChoice {
    Keep,
    Next,
    Pick(PathBuf),
}

impl Source {
    // Only a folder chosen directly may be expanded. A directory in a CSV is never a batch.
    fn sample(
        &self,
        gps_only: bool,
        current: Option<&Path>,
        choice: &SampleChoice,
        stop: &AtomicBool,
    ) -> Option<PathBuf> {
        let paths = self.paths(gps_only);
        let folder = match paths {
            [dir] if matches!(self, Self::Picked(_)) && dir.is_dir() => Some(dir),
            _ => None,
        };
        let eligible = |path: &Path| {
            if !export::supported(path) || !path.is_file() {
                return false;
            }
            if let Some(root) = folder {
                return path.starts_with(root)
                    && path
                        .ancestors()
                        .take_while(|p| p != root)
                        .all(|p| !p.is_symlink() && p.file_name().is_some());
            }
            (matches!(self, Self::Picked(_)) && paths.is_empty()) || paths.iter().any(|p| p == path)
        };
        match choice {
            SampleChoice::Pick(path) => return eligible(path).then(|| path.clone()),
            SampleChoice::Keep if current.is_some_and(eligible) => {
                return current.map(Path::to_owned);
            }
            _ => {}
        }

        let next = matches!(choice, SampleChoice::Next);
        let Some(dir) = folder else {
            let start = if next {
                paths
                    .iter()
                    .position(|p| Some(p.as_path()) == current)
                    .map_or(0, |i| i + 1)
            } else {
                0
            };
            return paths[start..]
                .iter()
                .chain(&paths[..start])
                .take_while(|_| !stop.load(Ordering::Relaxed))
                .find(|p| export::supported(p) && p.is_file())
                .cloned();
        };
        let mut first = None;
        let mut after = !next || current.is_none();
        // Iterate lazily, preserving a repeatable order without reading the entire tree.
        let mut stack = vec![dir.clone()];
        while let Some(path) = stack.pop() {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let Ok(stat) = path.symlink_metadata() else {
                continue;
            };
            if stat.is_dir() {
                let Ok(entries) = path.read_dir() else {
                    continue;
                };
                let start = stack.len();
                for entry in entries.flatten() {
                    if stop.load(Ordering::Relaxed) {
                        return None;
                    }
                    stack.push(entry.path());
                }
                stack[start..].sort_unstable_by(|a, b| b.cmp(a));
            } else if stat.is_file() && export::supported(&path) {
                if after {
                    return Some(path);
                }
                first.get_or_insert_with(|| path.clone());
                after = Some(path.as_path()) == current;
            }
        }
        first
    }
}

impl Redaction {
    pub(super) fn choose_sample(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |view, cx| {
                    view.select_sample(SampleChoice::Pick(path), cx)
                });
            }
        })
        .detach();
    }

    pub(super) fn select_sample(&mut self, choice: SampleChoice, cx: &mut Context<Self>) {
        self.cancel_preview();
        self.reset_result(cx);
        let source = self.source.clone();
        let gps = self.gps_only;
        let current = self.sample.clone();
        let explicit = matches!(choice, SampleChoice::Pick(_));
        if !explicit {
            self.preview = None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.preview_stop = Some(stop.clone());
        cx.spawn(async move |this, cx| {
            let cancel = stop.clone();
            let selected = cx
                .background_executor()
                .spawn(async move { source.sample(gps, current.as_deref(), &choice, &cancel) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                view.preview_stop = None;
                if explicit && selected.is_none() {
                    view.status = Some((
                        BarTone::Warning,
                        t(
                            "请选择待处理范围内的 JPEG 或 MP4。",
                            "Choose a JPEG or MP4 in the current selection.",
                        )
                        .into(),
                    ));
                } else {
                    view.sample = selected;
                    if view.sample.is_some() {
                        view.preview(None, cx);
                    } else {
                        view.jpeg_cache = None;
                        view.status = Some((
                            BarTone::Warning,
                            t(
                                "未找到可预览的 JPEG 或 MP4。",
                                "No available JPEG or MP4 to preview.",
                            )
                            .into(),
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, AtomicBool, SampleChoice, Source};
    use crate::table::RedactionList;

    #[test]
    fn samples_follow_the_batch_and_survive_reselection() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("sub");
        std::fs::create_dir(&folder).unwrap();
        let a = folder.join("a.jpg");
        let b = folder.join("b.mp4");
        for file in [&a, &b] {
            std::fs::write(file, []).unwrap();
        }
        let stop = AtomicBool::new(false);
        let source = Source::Picked(vec![dir.path().to_owned()].into());
        use SampleChoice::*;
        assert_eq!(source.sample(false, None, &Keep, &stop).as_ref(), Some(&a));
        assert_eq!(
            source.sample(false, Some(&b), &Keep, &stop).as_ref(),
            Some(&b)
        );
        assert_eq!(
            source.sample(false, Some(&b), &Next, &stop).as_ref(),
            Some(&a)
        );
        let list = Source::List(
            "tags.csv".into(),
            Arc::new(RedactionList {
                files: vec![a.clone(), b.clone()],
                gps_count: Some(1),
                failed: 0,
                unsupported: 0,
            }),
        );
        assert_eq!(
            list.sample(false, Some(&a), &Next, &stop).as_ref(),
            Some(&b)
        );
        assert_eq!(list.sample(true, Some(&b), &Keep, &stop).as_ref(), Some(&a));
        assert!(list.sample(true, Some(&a), &Pick(b), &stop).is_none());
    }
}
