// The conversation and composer on their own, fed from the fixture, so they
// can be developed and screenshot without a server.
//
//   cargo run --example conversation [-- flags]
//
//   --long         a 200-turn conversation instead of the reference screen
//   --markdown     add a turn exercising headings, lists, quotes, code, links
//   --links        add a turn with bold, italic and code in prose and a list,
//                  bare URLs in prose, inline code and a code block
//   --files        add a turn that changed twelve files with deep paths, in a
//                  session run from /tmp/ns (the changed-files list)
//   --open         open every step group (the reference shows them open)
//   --idle         no turn running (the button becomes Send)
//   --ask          two permission asks waiting (the card shows the first)
//   --question     an AskUserQuestion waiting instead (long descriptions)
//   --question-multi   one that allows several answers
//   --question-steps   three questions in one ask, the second multi-select
//   --mode M       the permission mode the composer shows (default auto)
//   --account A    the account the composer shows (default Shobit, of five)
//   --failover     auto-failover is looking for an account (the line above)
//   --moving       an account move to --account is under way
//   --text "..."   pre-fill the composer ("\n" for a new line)
//   --scroll N     scroll up N pixels after the first frame
//   --stream       stream a new reply in through set_conversation
//   --agents SPEC  the agents pill: 1, 3, 8 (running), done (3 finished)
//   --older        older turns are on disk (the "Earlier messages" row)
//   --width W      a window W wide instead of 1280
//   --drive SCRIPT after 3s, drive the window (src/drive.rs): move, shot, ...
//   --echo         answer what is sent: the message joins the log, a reply
//                  streams in and the turn finishes (for recording motion)
//   --keys "..."   then press keys through the window's real key dispatch:
//                  space-separated keystrokes ("shift-enter", "ctrl-a"), and
//                  "t:word" types each character of the word, and
//                  "click:X,Y" clicks at that window position
//   --toast KINDS  after 2.5s raise sample toasts, comma-separated, in order:
//                  error, success, info (the shell's toasts, drawn as it does)

use gpui::{
    App, Bounds, Context, Entity, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use kunai_desktop::assets::Assets;
use kunai_desktop::model::{self, Block, Conversation, DiffKind, DiffLine, FileDiff, PermissionAsk, Step, StepKind, Turn, UserMessage};
use kunai_desktop::theme;
use kunai_desktop::ui::composer::{Composer, ComposerEvent};
use kunai_desktop::ui::conversation::{ConversationEvent, ConversationView};
use std::borrow::Cow;
use std::time::Duration;

struct Root {
    conversation: Entity<ConversationView>,
    composer: Entity<Composer>,
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        div()
            .size_full()
            .flex()
            .bg(t.canvas)
            .text_color(t.text)
            .font_family(theme::SANS)
            .child(div().w(px(268.)).h_full().p_3().child(div().font_family(theme::SERIF).text_xl().child("kunai")))
            .child(
                div().flex_1().min_w_0().h_full().flex().flex_col().child(self.conversation.clone()).child(
                    // Wrapped as the shell wraps it, so what lines up with the
                    // composer here lines up in the app.
                    div().flex_none().px(px(28.)).pt(px(6.)).pb(px(18.)).child(div().w_full().max_w(px(760.)).mx_auto().child(self.composer.clone())),
                ),
            )
            .children(kunai_desktop::ui::shell::toast::render(_cx, 62.))
    }
}

const MARKDOWN: &str = "## What changed\n\nThe ring is now **circular**: `add` writes at `head` and wraps, and *nothing* is copied. See [the issue](https://example.com/issue/12).\n\n- Preallocation is gone; the slice grows as events arrive.\n- A full ring overwrites its oldest slot.\n  1. `since(seq)` walks from the tail.\n  2. The gap is replayed in order.\n\n> A reconnecting phone asks for everything after the last sequence it saw.\n\n```go\nfunc (r *ring) add(ev AppEvent) {\n\tif len(r.buf) < cap(r.buf) {\n\t\tr.buf = append(r.buf, ev)\n\t\treturn\n\t}\n\tr.buf[r.head] = ev\n\tr.head = (r.head + 1) % len(r.buf)\n}\n```\n\n| Case | Before | After |\n|---|---|---|\n| add, full | 0.49 ms | 78 ns |\n| idle session | 5.7 MB | 48 KB |\n\n---\n\nThat is all; ~~nothing~~ else moved.";

const LINKS: &str = "The fix is **really important** and *subtle*, see `ring.go` for the rest.\n\n- **#54:** the onboarding card asks for a name first.\n- **#55:** nothing else moved.\n\nThe pull request is https://github.com/HEGADE/kunai/pull/54, and (background at https://en.wikipedia.org/wiki/Rust_(programming_language)). Also www.example.com and [a named link](https://example.com/named).\n\nInline: `curl https://example.com/api` works.\n\n```sh\ncurl -s https://api.github.com/repos/HEGADE/kunai\nopen https://example.com/docs\n```";

fn step(kind: StepKind, verb: &str, target: &str, note: &str, ok: Option<bool>) -> Step {
    Step { kind, verb: verb.into(), target: target.into(), note: Some(note.into()), ok, ..Default::default() }
}

fn long_fixture() -> Conversation {
    let base = model::fixture();
    let mut turns = Vec::new();
    for i in 0..200 {
        let mut blocks = Vec::new();
        if i % 3 == 0 {
            blocks.push(Block::Steps {
                summary: format!("Worked for {}m {:02}s", i % 4, (i * 7) % 60),
                steps: vec![
                    step(StepKind::Read, "Read", &format!("internal/session/file{i}.go"), "120 lines", None),
                    step(StepKind::Run, "Ran", "go test ./...", "passed", Some(true)),
                ],
            });
        }
        let text = match i % 4 {
            0 => format!("Turn {i}. The change is small: `ring.add` no longer shifts, so a full ring costs **78 ns** per event."),
            1 => format!("Turn {i}. Three things to check:\n\n- the replay gap after `since`\n- the wrap at capacity\n- an idle session's memory\n\nAll three hold."),
            2 => format!("Turn {i}. Here is the core of it:\n\n```go\nr.buf[r.head] = ev\nr.head = (r.head + 1) % len(r.buf)\n```\n\nNothing else in the file moved, and the benchmark agrees with the reasoning above, which is the part that matters most for a long session on a small machine."),
            _ => format!("Turn {i}. A longer paragraph, to give the list rows of different heights. The session ring preallocated eight thousand slots and shifted the whole slice on every add once it was full, which is why a long session got slower the longer it ran."),
        };
        blocks.push(Block::Text(text));
        if i % 5 == 4 {
            blocks.push(Block::Diff(FileDiff {
                path: format!("internal/session/ring{i}.go"),
                added: 2,
                removed: 1,
                lines: vec![
                    DiffLine { kind: DiffKind::Removed, number: Some(40), text: "\t\tcopy(r.buf, r.buf[1:])".into() },
                    DiffLine { kind: DiffKind::Added, number: Some(40), text: "\t\tr.buf[r.head] = ev".into() },
                    DiffLine { kind: DiffKind::Added, number: Some(41), text: "\t\tr.head = (r.head + 1) % len(r.buf)".into() },
                ],
            }));
        }
        turns.push(Turn {
            user: Some(UserMessage { text: format!("Question number {i}: what does this part of the ring do?"), attachments: vec![] }),
            blocks,
            duration_ms: Some(12_000),
            key: i as u64,
            ..Default::default()
        });
    }
    turns.extend(base.turns.clone());
    Conversation { turns, ..base }
}

/// Agents for the pill: `n` running (agents with a command among them), or
/// "done" for three that have finished.
fn sample_agents(spec: &str) -> Vec<model::AgentRun> {
    let titles = [
        ("Build docked Settings panel", false),
        ("Explore usage page across machines", false),
        ("cargo build --release --all-targets", true),
        ("Every caller of ring.since", false),
        ("Benchmark the new add", false),
        ("cp -r /home/ninja/coding/kunai/desktop/target /home/ninja/coding/kunai/.claude/worktrees/agent-a00c764090b461cf7/desktop/target && cd /home/ninja/coding/kunai/.claude/worktrees/agent-a00c764090b461cf7/desktop && cargo build 2>&1 | grep -E \"^(error|warning)\" | head -60", true),
        ("Find where hello is built", false),
        ("Read the replay path", false),
    ];
    let done = spec == "done";
    let n = if done { 3 } else { spec.parse::<usize>().unwrap_or(3).clamp(1, titles.len()) };
    titles[..n]
        .iter()
        .enumerate()
        .map(|(i, (title, command))| model::AgentRun {
            id: format!("a{i}").into(),
            title: (*title).into(),
            activity: if *command { "Compiling kunai-desktop v0.1.0".into() } else { "Grep \"since(\" internal/".into() },
            elapsed_ms: [3_024_000, 130_000, 41_000, 64_000, 12_000, 8_000, 5_000, 2_000][i],
            running: !done,
            tool_use_id: format!("t{i}").into(),
            command: *command,
        })
        .collect()
}

/// --echo: the sent message joins the log at once, the button turns to Stop,
/// a reply streams in at a reading pace, and the turn finishes with its
/// footer, as a real session would.
fn echo_turn(
    text: String,
    conv: std::rc::Rc<std::cell::RefCell<Conversation>>,
    log: Entity<ConversationView>,
    composer: Entity<Composer>,
    cx: &mut App,
) {
    let push = |conv: &std::rc::Rc<std::cell::RefCell<Conversation>>, log: &Entity<ConversationView>, cx: &mut App| {
        let next = conv.borrow().clone();
        log.update(cx, |v, cx| v.set_conversation(next, cx));
    };
    {
        let mut c = conv.borrow_mut();
        let key = c.turns.iter().map(|t| t.key).max().unwrap_or(0) + 1;
        c.turns.push(Turn { user: Some(UserMessage { text, attachments: vec![] }), key, ..Default::default() });
        c.running = true;
        c.live = None;
        c.queued.clear();
        c.agents.clear();
    }
    push(&conv, &log, cx);
    composer.update(cx, |c, cx| c.set_state(true, "Opus 5.5".into(), Some("High".into()), cx));
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(700)).await;
        let words = "The ring keeps a head index now, so a full ring overwrites its oldest slot instead of shifting every event down by one. Nothing else had to change.";
        let mut said = String::new();
        for w in words.split(' ') {
            said.push_str(w);
            said.push(' ');
            conv.borrow_mut().turns.last_mut().unwrap().blocks = vec![Block::Text(said.trim_end().to_string())];
            let _ = cx.update(|cx| push(&conv, &log, cx));
            cx.background_executor().timer(Duration::from_millis(55)).await;
        }
        cx.background_executor().timer(Duration::from_millis(300)).await;
        {
            let mut c = conv.borrow_mut();
            c.running = false;
            let t = c.turns.last_mut().unwrap();
            t.footer = Some(model::TurnFooter {
                meta: "2s \u{b7} 1.2k new \u{b7} 18k cached \u{b7} $0.02".into(),
                new_tokens: 1200,
                cached_tokens: 18000,
                output_tokens: 140,
                reply: words.into(),
            });
        }
        let _ = cx.update(|cx| {
            push(&conv, &log, cx);
            composer.update(cx, |c, cx| c.set_state(false, "Opus 5.5".into(), Some("High".into()), cx));
        });
    })
    .detach();
}

fn option(label: &str, description: &str) -> model::QuestionOption {
    model::QuestionOption { label: label.into(), description: description.into() }
}

/// The owner's screenshot: one question, three options whose descriptions run
/// well past the card's width.
fn layout_question() -> model::Question {
    model::Question {
        question: "Where should the account icon sit in the top bar once the tabs are gone?".into(),
        header: "Center".into(),
        options: vec![
            option(
                "Centre it",
                "Account icon sits in the middle of the top bar, between the session title on the left and the actions on the right, so it reads as the window's identity rather than one more button.",
            ),
            option(
                "Keep it on the right",
                "Leave it where it is today, after the share and info buttons. Nothing moves for anyone who has learned where it lives, at the cost of a crowded right edge on a narrow window.",
            ),
            option("Move it to the sidebar", "Put it at the foot of the sidebar beside Settings, out of the top bar entirely."),
        ],
        multi: false,
    }
}

fn multi_question() -> model::Question {
    model::Question {
        question: "Which checks should run before every push?".into(),
        header: "Checks".into(),
        options: vec![
            option("Unit tests", "go test ./... and cargo test --lib, about forty seconds on this machine."),
            option("Type check", "svelte-check and tsc over the web app."),
            option("Lint", "clippy with warnings as errors, which currently fails on two files nobody has touched in a month."),
            option("End to end", "Spawns a real claude and drives a session over the websocket; slow and needs a login."),
        ],
        multi: true,
    }
}

fn branch_question() -> model::Question {
    model::Question {
        question: "Which branch should the fix land on?".into(),
        header: "Branch".into(),
        options: vec![option("nightly", "Ships with the next nightly build."), option("main", "")],
        multi: false,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    let value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();

    let mut conv = if has("--long") { long_fixture() } else { model::fixture() };
    if has("--markdown") {
        conv.turns.push(Turn {
            user: Some(UserMessage { text: "Summarise it with every kind of formatting.".into(), attachments: vec![model::FileChip { name: "ring.go".into(), media_type: "text/plain".into() }] }),
            blocks: vec![Block::Text(MARKDOWN.into())],
            duration_ms: None,
            ..Default::default()
        });
    }
    if has("--links") {
        conv.turns.push(Turn {
            user: Some(UserMessage { text: "Where is it?".into(), attachments: vec![] }),
            blocks: vec![Block::Text(LINKS.into())],
            duration_ms: None,
            ..Default::default()
        });
    }
    if has("--files") {
        conv.cwd = "/tmp/ns".into();
        let files = [
            ("/tmp/ns/internal/server/nativeproxy.go", 84, 12),
            ("/tmp/ns/internal/server/nativecodex.go", 22, 9),
            ("/tmp/ns/internal/server/nativegrok.go", 18, 7),
            ("/tmp/ns/internal/cliproxy/codex/resilience.go", 212, 0),
            ("/tmp/ns/internal/cliproxy/codex/proxy.go", 41, 30),
            ("/tmp/ns/internal/cliproxy/codex/translate_request.go", 6, 2),
            ("/tmp/ns/internal/cliproxy/grok/auth.go", 57, 14),
            ("/tmp/ns/internal/session/authfail.go", 33, 0),
            ("/tmp/ns/web/src/lib/context.ts", 12, 3),
            ("/tmp/ns/go.mod", 1, 1),
            ("/home/ninja/.claude/commands/kunai.md", 4, 0),
            ("/tmp/ns/desktop/src/ui/conversation/a/rather/deep/folder/that/keeps/going/and/going/changes.rs", 290, 0),
        ];
        let mut blocks = vec![Block::Text("Every native proxy now trims to the upstream window and always ends its stream. Twelve files moved.".into())];
        blocks.extend(files.iter().map(|(path, added, removed)| {
            let mut lines = vec![DiffLine { kind: DiffKind::Context, number: Some(10), text: "func (p *Proxy) serve(w http.ResponseWriter, r *http.Request) {".into() }];
            lines.extend((0..(*removed).min(4)).map(|i| DiffLine { kind: DiffKind::Removed, number: Some(11 + i), text: format!("\told := p.call{i}(r)") }));
            lines.extend((0..(*added).min(6)).map(|i| DiffLine { kind: DiffKind::Added, number: Some(11 + i), text: format!("\tfit := FitContextToWindow(req, ModelWindow(model)) // {i}") }));
            Block::Diff(FileDiff { path: (*path).into(), added: *added, removed: *removed, lines })
        }));
        conv.turns.push(Turn {
            user: Some(UserMessage { text: "Make every native proxy slide the context window and always end its stream.".into(), attachments: vec![] }),
            blocks,
            key: 2,
            ..Default::default()
        });
    }
    if has("--idle") {
        conv.running = false;
        conv.live = None;
        conv.agents.clear();
        conv.queued.clear();
    }
    if has("--ask") {
        conv.pending = vec![
            PermissionAsk {
                id: "r1".into(),
                tool: "Bash".into(),
                title: "Claude wants to run a command".into(),
                detail: Some("git push origin refs/heads/nightly".into()),
                question: false,
                questions: vec![],
            },
            PermissionAsk { id: "r2".into(), tool: "Write".into(), title: "Claude wants to write a file".into(), detail: None, question: false, questions: vec![] },
        ];
    }
    if has("--question") || has("--question-multi") || has("--question-steps") {
        let questions = if has("--question-multi") {
            vec![multi_question()]
        } else if has("--question-steps") {
            vec![layout_question(), multi_question(), branch_question()]
        } else {
            vec![layout_question()]
        };
        conv.pending = vec![PermissionAsk {
            id: "r3".into(),
            tool: "AskUserQuestion".into(),
            title: questions[0].question.clone(),
            detail: None,
            question: true,
            questions,
        }];
        // The session is waiting on the person, as the server reports it.
        if let Some(live) = conv.live.as_mut() {
            live.label = "Waiting for your answer".into();
            live.waiting = true;
            live.done = 0;
            live.settled = false;
        }
    }
    if has("--older") {
        conv.more_history = true;
    }
    if let Some(spec) = value("--agents") {
        conv.agents = sample_agents(&spec);
    }
    let width = value("--width").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1280.);
    let drive = value("--drive");
    let open = has("--open");
    let text = value("--text").map(|s| s.replace("\\n", "\n"));
    let scroll = value("--scroll").and_then(|s| s.parse::<f32>().ok());
    let keys = value("--keys").unwrap_or_default();
    let mode = value("--mode").unwrap_or_else(|| "auto".into());
    let account = value("--account").unwrap_or_else(|| "Shobit".into());
    let moving = has("--moving");
    if has("--failover") {
        conv.failover = Some((true, "Out of quota \u{b7} finding an account with headroom\u{2026}".into()));
    }
    let stream = has("--stream");
    let echo = has("--echo");
    let toasts = value("--toast");
    if stream {
        conv.turns.push(Turn {
            user: Some(UserMessage { text: "Now explain the replay path.".into(), attachments: vec![] }),
            blocks: vec![Block::Text(String::new())],
            duration_ms: None,
            ..Default::default()
        });
    }

    gpui_platform::application().with_assets(Assets).run(move |cx: &mut App| {
        let fonts: Vec<Cow<'static, [u8]>> = theme::FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
        kunai_desktop::ui::motion::init(cx);
        if let Err(e) = cx.text_system().add_fonts(fonts) {
            eprintln!("fonts: {e:#}");
        }
        kunai_desktop::ui::composer::bind_keys(cx);
        let bounds = Bounds::centered(None, size(px(width), px(820.)), cx);
        let window = cx
            .open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |window, cx| {
                let running = conv.running;
                let model_label = conv.model_label.clone();
                let effort = conv.effort_label.clone();
                let conversation = cx.new(|cx| {
                    let mut v = ConversationView::new(conv.clone());
                    if open {
                        v.set_all_steps_open(true, cx);
                    }
                    v
                });
                let conv_for_box = conv.clone();
                let composer = cx.new(|cx| {
                    let mut c = Composer::new();
                    c.set_state(running, model_label, effort, cx);
                    // The meter and the failover line, as the shell feeds them.
                    c.set_conversation_state(&conv_for_box, cx);
                    c.set_choices(
                        kunai_desktop::ui::composer::Choices {
                            groups: vec![kunai_desktop::ui::composer::ModelGroup {
                                title: "Claude".into(),
                                account: "Claude".into(),
                                current: true,
                                models: [("opus", "Opus 5.5"), ("sonnet", "Sonnet 5.5"), ("haiku", "Haiku 5.5"), ("fable", "Fable 5.2")]
                                    .iter()
                                    .map(|(a, b)| (a.to_string(), b.to_string()))
                                    .collect(),
                                ..Default::default()
                            }],
                            brand: Default::default(),
                            model: "opus".into(),
                            effort: "high".into(),
                            mode: mode.clone(),
                            placeholder: "",
                            provider: false,
                            new_session: false,
                            accounts: {
                                use kunai_desktop::ui::brand::Brand;
                                use kunai_desktop::ui::composer::AccountChoice;
                                [
                                    ("Claude", Brand::Claude, Some(41.), None),
                                    ("work", Brand::Claude, Some(12.), None),
                                    ("Shobit", Brand::Claude, Some(93.), None),
                                    ("Grok", Brand::Xai, None, Some("Signed out")),
                                    ("Codex", Brand::OpenAi, Some(64.), None),
                                ]
                                .iter()
                                .map(|(n, b, used, status)| AccountChoice {
                                    name: n.to_string(),
                                    brand: *b,
                                    used: *used,
                                    status: status.map(String::from),
                                })
                                .collect()
                            },
                            account: account.clone(),
                            moving,
                        },
                        cx,
                    );
                    if let Some(text) = &text {
                        c.set_text(text, cx);
                    }
                    c
                });
                composer.update(cx, |c, cx| c.focus(window, cx));
                if echo {
                    let (log, conv) = (conversation.clone(), std::rc::Rc::new(std::cell::RefCell::new(conv.clone())));
                    cx.subscribe(&composer, move |composer, ev: &ComposerEvent, cx| {
                        if let ComposerEvent::Send(text) = ev {
                            echo_turn(text.clone(), conv.clone(), log.clone(), composer, cx);
                        }
                    })
                    .detach();
                }
                cx.subscribe(&composer, |_, ev: &ComposerEvent, _| match ev {
                    ComposerEvent::Send(s) => println!("send: {s:?}"),
                    ComposerEvent::Stop => println!("stop"),
                    ComposerEvent::SetModel(m) => println!("model {m}"),
                    ComposerEvent::SetEffort(e) => println!("effort {e}"),
                    ComposerEvent::SetMode(m) => println!("mode {m}"),
                    other => println!("composer {other:?}"),
                })
                .detach();
                let composer_for_q = composer.clone();
                cx.subscribe(&conversation, move |conv, ev: &ConversationEvent, cx| match ev {
                    // As the shell does: the card takes the keyboard from an empty composer.
                    ConversationEvent::QuestionShown => {
                        if composer_for_q.read(cx).text().trim().is_empty() {
                            conv.update(cx, |v, cx| v.focus_question(cx));
                        }
                        println!("question shown");
                    }
                    ConversationEvent::EditQueued(id) => println!("edit queued {id}"),
                    ConversationEvent::RemoveQueued(id) => println!("remove queued {id}"),
                    ConversationEvent::Answer { id, allow, always } => println!("answer {id} allow={allow} always={always}"),
                    ConversationEvent::OpenAgent(id) => println!("open agent {id}"),
                    ConversationEvent::Answers { id, answers } => println!("answers {id} {answers:?}"),
                    _ => println!("conversation event"),
                })
                .detach();
                cx.new(|_| Root { conversation, composer })
            })
            .expect("open window");
        // A reply streaming in through set_conversation, the way the data side
        // will drive it: the log should follow it unless scrolled up.
        if stream {
            let mut conv = conv.clone();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_millis(3000)).await;
                for i in 0..60 {
                    if let Some(Block::Text(s)) = conv.turns.last_mut().and_then(|t| t.blocks.last_mut()) {
                        s.push_str(if i % 12 == 11 { "The gap is replayed in order.\n\n" } else { "A reconnecting client sends the last sequence it saw, " });
                    }
                    let next = conv.clone();
                    window.update(cx, |root, _, cx| root.conversation.update(cx, |v, cx| v.set_conversation(next, cx))).ok();
                    cx.background_executor().timer(Duration::from_millis(60)).await;
                }
            })
            .detach();
        }
        if let Some(script) = drive.clone() {
            kunai_desktop::drive::drive(window.into(), script, Duration::from_secs(3), cx);
        }
        // Driven after the first frames: scrolling in steps lets the list
        // measure rows as it goes (it only knows the heights it has seen),
        // and keystrokes go through the same dispatch as a real keyboard.
        let keys = keys.clone();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_millis(2500)).await;
            let mut left = scroll.unwrap_or(0.);
            while left > 0. {
                let step = left.min(600.);
                left -= step;
                window.update(cx, |root, _, cx| root.conversation.update(cx, |v, cx| v.scroll_by(px(-step), cx))).ok();
                cx.background_executor().timer(Duration::from_millis(40)).await;
            }
            for token in keys.split_whitespace() {
                if let Some(at) = token.strip_prefix("click:") {
                    let mut xy = at.split(',').filter_map(|v| v.parse::<f32>().ok());
                    let (Some(x), Some(y)) = (xy.next(), xy.next()) else { continue };
                    let position = gpui::point(px(x), px(y));
                    cx.update_window(window.into(), |_, window, cx| {
                        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
                        let down = MouseDownEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() };
                        window.dispatch_event(PlatformInput::MouseDown(down), cx);
                        let up = MouseUpEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() };
                        window.dispatch_event(PlatformInput::MouseUp(up), cx);
                    })
                    .ok();
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                    continue;
                }
                let strokes: Vec<String> = match token.strip_prefix("t:") {
                    Some(text) => text.chars().map(|c| c.to_string()).collect(),
                    None => vec![token.to_string()],
                };
                for s in strokes {
                    // update_window, not window.update: the latter holds the
                    // root view, which the dispatched key needs to reach.
                    cx.update_window(window.into(), |_, window, cx| {
                        if let Ok(ks) = Keystroke::parse_with_os(&s, cx.platform_info().os) {
                            window.dispatch_keystroke(ks, cx);
                        }
                    })
                    .ok();
                    cx.background_executor().timer(Duration::from_millis(15)).await;
                }
            }
        })
        .detach();
        // Raised late, so a screenshot taken a few seconds in catches a
        // toast that dismisses itself while it is still on screen.
        if let Some(kinds) = toasts.clone() {
            cx.spawn(async move |cx| {
                use kunai_desktop::ui::shell::toast;
                cx.background_executor().timer(Duration::from_millis(2500)).await;
                cx.update(|cx| {
                    for k in kinds.split(',') {
                        match k.trim() {
                            "error" => toast::error(
                                cx,
                                "Could not move to work",
                                Some("The account is signed out. Sign in again from Settings, then try the move once more.".into()),
                            ),
                            "success" => toast::success(cx, "Now on Shobit", Some("The new account re-reads the conversation once.".into())),
                            _ => toast::info(cx, "Copied", None),
                        }
                    }
                });
                window.update(cx, |_, _, cx| cx.notify()).ok();
            })
            .detach();
        }
        cx.activate(true);
    });
}
