// What the workspace does: loading and following the draft, deciding on a
// finding, applying or copying a fix, asking, editing, posting, stopping,
// resuming, and the keys that drive it.

use super::*;

impl ReviewsView {
    pub(super) fn ws_id(&self) -> String {
        self.ws.as_ref().map(|w| w.id.clone()).unwrap_or_default()
    }

    pub(in crate::ui::reviews) fn load_draft(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        let (client, id) = (self.client.clone(), ws.id.clone());
        ws._load = Some(cx.spawn(async move |this, cx| {
            let c = client.clone();
            let i = id.clone();
            let (res, live) = cx.background_spawn(async move { (c.review_draft(&i), c.sessions().ok()) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(live) = live {
                    this.live = live;
                }
                let Some(ws) = this.ws.as_mut().filter(|w| w.id == id) else { return };
                ws.pending = false;
                match res {
                    Ok(d) => {
                        ws.draft = Some(d);
                        ws.error = None;
                    }
                    Err(e) => ws.error = Some(format!("{e:#}")),
                }
                let n = ws.findings().len();
                if ws.active >= n {
                    ws.active = n.saturating_sub(1);
                }
                this.follow_draft(cx);
                cx.notify();
            });
        }));
    }

    /// While the review works: the clock each second, the draft every three.
    /// Stops the moment the server says it is no longer running.
    pub(super) fn follow_draft(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        if !(ws.reviewing() || ws.blocked().is_some()) {
            ws._follow = None;
            return;
        }
        if ws._follow.is_some() {
            return;
        }
        let id = ws.id.clone();
        ws._follow = Some(cx.spawn(async move |this, cx| {
            for tick in 1.. {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.ws.as_ref().is_none_or(|w| w.id != id) {
                            return false;
                        }
                        cx.notify();
                        if tick % 3 == 0 {
                            this.load_draft(cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    pub(super) fn with_ws(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Workspace)) {
        if let Some(ws) = self.ws.as_mut() {
            f(ws);
            cx.notify();
        }
    }

    pub(super) fn decide(&mut self, v: Option<Verdict>, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        if ws.posted() {
            return;
        }
        let Some(f) = ws.findings().get(ws.active).cloned() else { return };
        match v {
            Some(v) => ws.verdicts.insert(f.index, v),
            None => ws.verdicts.remove(&f.index),
        };
        cx.notify();
    }

    pub(super) fn go(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        let n = ws.findings().len();
        ws.active = deck::step(i, 0, n);
        // The pane's children are the summary and then each finding.
        ws.scroll.scroll_to_top_of_item(ws.active + 1);
        ws.spy = false;
        cx.notify();
    }

    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut().filter(|w| !w.stopping) else { return };
        ws.stopping = true;
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.stop_review(&id) }).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| w.stopping = false);
                match res {
                    Ok(()) => this.toast(false, "Review stopped", "Nothing was posted. The conversation is still there to read.", cx),
                    Err(e) => this.toast(true, format!("{e:#}"), "", cx),
                }
                this.load_draft(cx);
            });
        })
        .detach();
    }

    pub(super) fn resume(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut().filter(|w| !w.resuming) else { return };
        ws.resuming = true;
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.resume_review(&id) }).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| w.resuming = false);
                match res {
                    Ok(r) => this.toast(false, format!("Resumed at {}", r.phase), "The survey and anything already found were kept.", cx),
                    Err(e) => this.toast(true, "Could not resume the review", format!("{e:#}"), cx),
                }
                this.load_draft(cx);
            });
        })
        .detach();
    }

    /// Opens the reviewer's conversation. The wake goes first and always: a
    /// review's session ends and its checkout is swept, so the ordinary reopen
    /// cannot bring it back, and the server can (it is idempotent, so a live
    /// review pays one round trip).
    pub(super) fn talk(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut().filter(|w| !w.waking) else { return };
        ws.waking = true;
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let c = client.clone();
            let i = id.clone();
            let res = cx.background_spawn(async move { c.reopen_review(&i) }).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| w.waking = false);
                match res {
                    Ok(id) => cx.emit(ReviewsEvent::OpenSession(id)),
                    // A wake that fails is fatal only when nothing is there:
                    // a session still live does not need one.
                    Err(e) if this.live.iter().any(|m| m.id == id) => {
                        let _ = e;
                        cx.emit(ReviewsEvent::OpenSession(id));
                    }
                    Err(e) => this.toast(true, "Could not reopen the reviewer", format!("{e:#}"), cx),
                }
            });
        })
        .detach();
    }

    /// Writes one finding's fix into the working checkout. The server matches
    /// on the quoted text, so a file that has moved on is refused rather than
    /// written at a stale line, and it does not commit: `git diff` is the
    /// whole record of what this did.
    pub(super) fn apply(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        let Some(f) = ws.findings().get(ws.active).cloned() else { return };
        if ws.applying.is_some() || ws.applied.contains(&f.index) {
            return;
        }
        ws.applying = Some(f.index);
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        let (index, file) = (f.index, f.file.clone());
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.apply_review_fix(&id, index, &file) }).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| w.applying = None);
                match res {
                    Ok(r) => {
                        this.with_ws(cx, |w| {
                            w.applied.insert(index);
                        });
                        let base = r.file.rsplit('/').next().unwrap_or(&r.file).to_string();
                        this.toast(
                            false,
                            format!("Applied to {base}:{}", r.line),
                            format!("\u{2212}{} +{}, not committed \u{2014} git diff has it.", r.removed, r.added),
                            cx,
                        );
                    }
                    Err(e) => this.toast(true, format!("{e:#}"), "", cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn copy_fix(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        let Some(f) = ws.findings().get(ws.active).cloned() else { return };
        let text = match deck::fix_of(&f) {
            Fix::Patch => f.patch.as_ref().map(|p| p.lines.iter().map(|l| format!("{} {}", l.sign, l.text)).collect::<Vec<_>>().join("\n")).unwrap_or_default(),
            Fix::Text(t) => t,
            Fix::None => return,
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        ws.copied = Some(f.index);
        cx.notify();
        let index = f.index;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1400)).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| {
                    if w.copied == Some(index) {
                        w.copied = None;
                    }
                })
            });
        })
        .detach();
    }

    pub(super) fn post(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        if ws.posting || ws.posted() || ws.draft.is_none() || ws.reviewing() || ws.stopped() || ws.blocked().is_some() {
            return;
        }
        ws.posting = true;
        // Dismissed findings are the only ones held back: silence is not a
        // dismissal.
        let keep = deck::keep(&ws.findings(), &ws.verdicts);
        let edits = deck::edit_payload(&ws.edits);
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.post_review(&id, &keep, &edits) }).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| w.posting = false);
                if let Err(e) = res {
                    this.toast(true, format!("{e:#}"), "", cx);
                }
                // Re-read rather than patching: the server decides what went out.
                this.load_draft(cx);
            });
        })
        .detach();
    }

    /// Done: the agent and its throwaway checkout go, the draft stays on disk.
    pub(super) fn finish(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut().filter(|w| !w.finishing) else { return };
        ws.finishing = true;
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.close_session(&id) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = res {
                    // Already ended is the same outcome.
                    let msg = format!("{e:#}");
                    if !msg.contains("not found") && !msg.contains("404") {
                        this.toast(true, msg, "", cx);
                    }
                }
                this.back_to_list(cx);
            });
        })
        .detach();
    }

    pub(super) fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_ref() else { return };
        let Some(f) = ws.findings().get(ws.active).cloned() else { return };
        let title_text = deck::title_of(&f, &ws.edits).to_string();
        let body_text = deck::body_of(&f, &ws.edits).to_string();
        let severity = deck::effective_severity(&f, &ws.edits).to_string();
        let title = cx.new(|cx| {
            let mut b = TextBox::new("Title", false, cx).with_size(15.);
            b.set_text(&title_text, cx);
            b
        });
        let body = cx.new(|cx| {
            let mut b = TextBox::new("What is wrong, and why it matters", true, cx);
            b.set_text(&body_text, cx);
            b
        });
        for b in [&title, &body] {
            cx.subscribe(b, |this, _, ev: &TextBoxEvent, cx| match ev {
                TextBoxEvent::Submit => this.save_edit(cx),
                TextBoxEvent::Cancel => this.with_ws(cx, |w| w.editing = None),
                TextBoxEvent::Changed => cx.notify(),
            })
            .detach();
        }
        title.update(cx, |b, cx| b.focus(window, cx));
        if let Some(ws) = self.ws.as_mut() {
            ws.editing = Some(Editor { index: f.index, title, body, severity });
        }
        cx.notify();
    }

    pub(super) fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        let Some(ed) = ws.editing.take() else { return };
        let Some(f) = ws.draft.as_ref().and_then(|d| d.findings.iter().find(|f| f.index == ed.index)).cloned() else { return };
        let edit = FindingEdit {
            title: ed.title.read(cx).content.trim().to_string(),
            body: ed.body.read(cx).content.trim().to_string(),
            severity: ed.severity.clone(),
        };
        // Back to the record when nothing differs, so the edit list holds
        // only real changes.
        if edit.title == f.title && edit.body == f.body && edit.severity == f.severity {
            ws.edits.remove(&f.index);
        } else if !edit.title.is_empty() {
            ws.edits.insert(f.index, edit);
        }
        // The overrule can move the row; keep the cursor on the same finding.
        if let Some(pos) = ws.findings().iter().position(|x| x.index == f.index) {
            ws.active = pos;
        }
        cx.notify();
    }

    pub(in crate::ui::reviews) fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_ref() else { return };
        // A key typed into a field is text, not a command.
        if self.filter.read(cx).is_focused(window)
            || ws.editing.as_ref().is_some_and(|e| e.title.read(cx).is_focused(window) || e.body.read(cx).is_focused(window))
        {
            return;
        }
        let rails = ws.show_rails();
        let n = ws.findings().len();
        let active = ws.active;
        let k = &ev.keystroke;
        let m = &k.modifiers;
        if (m.platform || m.control) && k.key == "enter" {
            self.post(cx);
            cx.stop_propagation();
            return;
        }
        if m.platform || m.control || m.alt {
            return;
        }
        match k.key.as_str() {
            "j" if rails => self.go(deck::step(active, 1, n), cx),
            "k" if rails => self.go(deck::step(active, -1, n), cx),
            "a" if rails => self.decide(Some(Verdict::Accept), cx),
            "x" if rails => self.decide(Some(Verdict::Dismiss), cx),
            "[" if rails => self.with_ws(cx, |w| w.left_open = !w.left_open),
            "]" if rails => self.with_ws(cx, |w| w.right_open = !w.right_open),
            _ => return,
        }
        cx.stop_propagation();
    }
}
