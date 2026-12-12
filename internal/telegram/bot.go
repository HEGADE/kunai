package telegram

import (
	"context"
	"errors"
	"fmt"
	"log"
	"strings"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/pathguard"
	"github.com/hegade/kunai/internal/session"
	"os"
	"path/filepath"
)

// pollBackoff is how long to wait after a failed poll. Telegram being briefly
// unreachable is ordinary (a laptop changing networks), so it retries quietly
// rather than giving up on the bot for the life of the process.
const pollBackoff = 5 * time.Second

// Bot connects a Telegram chat to kunai's sessions.
type Bot struct {
	mgr Sessions
	st  *Store

	mu       sync.Mutex
	api      *Client
	token    string
	watchers map[int64]context.CancelFunc // chat id -> stop its event pump

	// charts holds render_chart inputs between the call and its answer, keyed
	// by tool_use id; see chartCall.
	charts chartCalls

	// powerStop stops the working sessions on a machine for the button on a
	// power alert, and reports how many. Nil until the server wires it.
	powerStop func(ctx context.Context, machine string) (int, error)
}

// New builds a bot over a store. Call Run to start it.
func New(st *Store, mgr Sessions) *Bot {
	return &Bot{mgr: mgr, st: st, watchers: map[int64]context.CancelFunc{}}
}

// idleCheck is how often a bot with no token looks again. The token arrives from
// the app rather than a restart, so the loop waits for one instead of exiting.
const idleCheck = 5 * time.Second

// client returns a client for the current token, rebuilding it when the token
// changes under us (someone saved a new one in the app).
func (b *Bot) client() (*Client, string) {
	tok := b.st.token()
	b.mu.Lock()
	defer b.mu.Unlock()
	if tok != b.token || b.api == nil {
		b.api, b.token = NewClient(tok), tok
	}
	return b.api, tok
}

// mustAPI returns the current client, rebuilding it if the token changed.
func (b *Bot) mustAPI() *Client {
	api, _ := b.client()
	return api
}

// policy is the current redaction policy, read fresh so a change in the app
// takes effect on the next message rather than the next restart.
func (b *Bot) policy() Policy {
	if b.st.detail() {
		return Policy{ToolInputs: true, ToolOutputs: true}
	}
	return StrictPolicy()
}

// Run polls for updates until ctx is cancelled. It is the only long-lived
// goroutine the bot owns; everything else hangs off a chat.
func (b *Bot) Run(ctx context.Context) {
	// Re-attach chats that were driving a session before the restart, so a
	// reboot does not silently strand a conversation.
	b.resumeWatchers(ctx)

	announced := ""
	for {
		if ctx.Err() != nil {
			return
		}
		api, tok := b.client()
		if tok == "" {
			// No token yet. It is set in the app, so wait for one rather than
			// making someone restart kunai after saving it.
			select {
			case <-ctx.Done():
				return
			case <-time.After(idleCheck):
			}
			continue
		}
		if tok != announced {
			log.Print("telegram: connected")
			announced = tok
		}
		updates, err := api.GetUpdates(ctx, b.st.offset())
		if err != nil {
			if ctx.Err() != nil {
				return
			}
			log.Printf("telegram: poll failed: %v", err)
			select {
			case <-ctx.Done():
				return
			case <-time.After(pollBackoff):
			}
			continue
		}
		for _, u := range updates {
			// Advance past this update before handling it. A handler that panics
			// or a restart mid-handle must not replay the same command forever.
			b.st.setOffset(u.UpdateID + 1)
			b.handle(ctx, u)
		}
	}
}

// handle dispatches one update. Everything is gated on the allow list first:
// talking to this bot is equivalent to a shell on the machine.
func (b *Bot) handle(ctx context.Context, u Update) {
	switch {
	case u.Message != nil:
		if !b.authorized(ctx, u.Message.Chat.ID, u.Message.From) {
			return
		}
		b.handleMessage(ctx, u.Message)
	case u.Callback != nil:
		b.handleCallback(ctx, u.Callback)
	}
}

// authorized reports whether the sender may drive kunai. A stranger is not
// simply refused: they get a pairing code to read out, which the owner approves
// in the app. That is the whole enrolment flow, and it means nobody has to go
// hunting for their numeric user id in a log.
func (b *Bot) authorized(ctx context.Context, chatID int64, from *User) bool {
	if from == nil {
		return false
	}
	if b.st.Allows(from.ID) {
		return true
	}
	code := b.st.Ask(from.ID, displayName(from), from.Username)
	log.Printf("telegram: pairing requested by %d (code %s)", from.ID, code)
	b.say(ctx, chatID, "Not connected yet.\n\nYour code is "+code+
		"\n\nApprove it in kunai, under Channels. It expires in an hour.")
	return false
}

// displayName is what the owner sees when approving, so a name beats a number.
func displayName(u *User) string {
	if u.FirstName != "" {
		return u.FirstName
	}
	if u.Username != "" {
		return "@" + u.Username
	}
	return ""
}

func (b *Bot) handleMessage(ctx context.Context, m *Message) {
	// A message carrying a file has no Text -- what the sender typed is the Caption
	// -- so this has to be checked before the command parse, which would otherwise
	// read a screenshot as an empty prompt and silently drop it.
	if files := inboundFiles(m); len(files) > 0 {
		b.promptWithFiles(ctx, m.Chat.ID, strings.TrimSpace(m.Caption), files)
		return
	}
	cmd := ParseCommand(m.Text)
	if cmd.IsPrompt() {
		b.prompt(ctx, m.Chat.ID, cmd.Arg)
		return
	}
	switch cmd.Name {
	case CmdStart, CmdHelp:
		b.say(ctx, m.Chat.ID, HelpText)
	case CmdNew:
		b.newSession(ctx, m.Chat.ID, cmd.Arg)
	case CmdSessions:
		b.listSessions(ctx, m.Chat.ID)
	case CmdUse:
		b.useSession(ctx, m.Chat.ID, cmd.Arg)
	case CmdResume:
		b.resumeSession(ctx, m.Chat.ID, cmd.Arg)
	case CmdStatus:
		b.status(ctx, m.Chat.ID)
	case CmdStop:
		b.withSession(ctx, m.Chat.ID, func(s *session.Session) {
			if err := s.Interrupt(); err != nil {
				b.say(ctx, m.Chat.ID, "Could not stop it: "+err.Error())
				return
			}
			b.say(ctx, m.Chat.ID, "Stopped.")
		})
	case CmdModel:
		b.offerModels(ctx, m.Chat.ID)
	case CmdMode:
		b.offerModes(ctx, m.Chat.ID)
	case CmdGet:
		b.sendFileToChat(ctx, m.Chat.ID, cmd.Arg)
	case CmdEnd:
		b.endSession(ctx, m.Chat.ID)
	default:
		b.say(ctx, m.Chat.ID, "Unknown command. Send /help.")
	}
}

// handleCallback dispatches a tap on an inline button. Every action settles the
// message it came from, so a button never sits there looking unanswered, and
// each one is its own method: adding a button should not mean editing a branch
// that also answers permission prompts.
func (b *Bot) handleCallback(ctx context.Context, q *CallbackQuery) {
	var chatID int64
	if q.Message != nil {
		chatID = q.Message.Chat.ID
	}
	if !b.authorized(ctx, chatID, q.From) {
		_ = b.mustAPI().AnswerCallback(ctx, q.ID, "Not authorised")
		return
	}
	action, arg, ok := ParseCallback(q.Data)
	if !ok {
		// A button from an older build, or one we no longer understand. Answer
		// it anyway: Telegram spins it forever otherwise.
		_ = b.mustAPI().AnswerCallback(ctx, q.ID, "")
		return
	}
	switch action {
	case CallbackApprove, CallbackDeny:
		b.answerPermission(ctx, chatID, q, action, arg)
	case CallbackResume:
		b.resumeFromButton(ctx, chatID, q, arg)
	case CallbackModel:
		b.applyModel(ctx, chatID, q, arg)
	case CallbackMode:
		b.applyMode(ctx, chatID, q, arg)
	case CallbackPowerStop:
		b.stopForPower(ctx, chatID, q, arg)
	}
}

// SetPowerStop wires the action behind a power alert's "Stop N sessions".
func (b *Bot) SetPowerStop(fn func(ctx context.Context, machine string) (int, error)) {
	b.mu.Lock()
	b.powerStop = fn
	b.mu.Unlock()
}

// Ready reports whether the bot has a token and somebody to talk to, which is
// what the Power page's "1 chat" counts.
func (b *Bot) Ready() (chats int, ok bool) {
	tok, people, _, _ := b.st.Snapshot()
	return len(people), tok != ""
}

// Broadcast sends text to every paired chat, with an optional keyboard. A
// private chat's id is its person's id, so the allow list is the address list.
// It is how a power alert reaches Telegram: plain text, the title on the first
// line and the body on the second, the same as everything the bot says itself.
func (b *Bot) Broadcast(ctx context.Context, text string, kb *InlineKeyboard) int {
	tok, people, _, _ := b.st.Snapshot()
	if tok == "" {
		return 0
	}
	for _, p := range people {
		b.sayWith(ctx, p.ID, text, kb)
	}
	return len(people)
}

// PowerStopKeyboard is the one button a low or critical power alert carries.
// A machine id too long for Telegram's 64-byte callback cap gets no button,
// rather than one Telegram would refuse along with the whole message.
func PowerStopKeyboard(label, machine string) *InlineKeyboard {
	data := callbackData(CallbackPowerStop, machine)
	if len(data) > maxCallbackBytes {
		return nil
	}
	return &InlineKeyboard{Rows: [][]InlineButton{{{Text: label, Data: data}}}}
}

// stopForPower is the power alert's button. It settles the message whatever
// happens, so the button never sits there looking unanswered; the alert saying
// how many were stopped follows through the ordinary alert path.
func (b *Bot) stopForPower(ctx context.Context, chatID int64, q *CallbackQuery, machine string) {
	b.mu.Lock()
	fn := b.powerStop
	b.mu.Unlock()
	if fn == nil {
		_ = b.mustAPI().AnswerCallback(ctx, q.ID, "Not available")
		return
	}
	n, err := fn(ctx, machine)
	answer := ""
	switch {
	case err != nil:
		answer = "Could not reach " + machine
	case n == 0:
		answer = "Nothing was running"
	case n == 1:
		answer = "Stopped 1 session"
	default:
		answer = fmt.Sprintf("Stopped %d sessions", n)
	}
	_ = b.mustAPI().AnswerCallback(ctx, q.ID, answer)
	if err == nil && q.Message != nil && q.Message.Text != "" {
		// Drop the button: it has done its one job.
		_ = b.mustAPI().Edit(ctx, chatID, q.Message.MessageID, q.Message.Text, nil)
	}
}

// answerPermission resolves a can_use_tool ask from the Approve/Deny buttons.
func (b *Bot) answerPermission(ctx context.Context, chatID int64, q *CallbackQuery, action, requestID string) {
	sess, found := b.current(chatID)
	if !found {
		_ = b.mustAPI().AnswerCallback(ctx, q.ID, "That session is gone")
		return
	}
	behavior, answer := "allow", "Approved"
	if action == CallbackDeny {
		behavior, answer = "deny", "Denied"
	}
	if err := sess.ResolvePermission(requestID, behavior, false, nil); err != nil {
		_ = b.mustAPI().AnswerCallback(ctx, q.ID, "Could not answer")
		return
	}
	_ = b.mustAPI().AnswerCallback(ctx, q.ID, answer)
	// Replace the buttons with the outcome, so the message reads as settled
	// rather than still waiting.
	if q.Message != nil {
		_ = b.mustAPI().Edit(ctx, chatID, q.Message.MessageID, answer+".", nil)
	}
}

// resumeFromButton is the one-tap version of /resume, including on a message
// from days ago: the button carries the id, so old offers keep working.
func (b *Bot) resumeFromButton(ctx context.Context, chatID int64, q *CallbackQuery, id string) {
	_ = b.mustAPI().AnswerCallback(ctx, q.ID, "Resuming")
	b.resumeSession(ctx, chatID, id)
}

// --- commands ---

func (b *Bot) newSession(ctx context.Context, chatID int64, dir string) {
	if dir == "" {
		b.say(ctx, chatID, "Give it a directory: /new /path/to/project")
		return
	}
	startCtx, cancel := b.startBudget(ctx)
	defer cancel()

	sess, err := b.mgr.Start(startCtx, dir)
	if err != nil {
		b.say(ctx, chatID, "Could not start it: "+err.Error())
		return
	}
	b.bind(ctx, chatID, sess)
	b.say(ctx, chatID, "Started in "+dir+". Send a message to prompt it.")
}

// resumeSession brings a closed session back, with its conversation. A bare
// /resume lists what there is to bring back rather than failing: on a phone,
// remembering a session id is not a reasonable thing to ask.
func (b *Bot) resumeSession(ctx context.Context, chatID int64, id string) {
	if id == "" {
		out := resumeList(b.mgr.Recent(recentToOffer), time.Now())
		b.sayWith(ctx, chatID, out.Text, out.Keyboard)
		return
	}
	startCtx, cancel := b.startBudget(ctx)
	defer cancel()

	sess, err := b.mgr.Resume(startCtx, id)
	if err != nil {
		b.say(ctx, chatID, "Could not resume it: "+err.Error())
		return
	}
	b.bind(ctx, chatID, sess)
	m := sess.Meta()
	b.say(ctx, chatID, "Back in "+m.Cwd+", where you left off. Send a message to carry on.")
}

// recentToOffer bounds a bare /resume. A phone screen holds a handful; the app
// is where the whole history lives.
const recentToOffer = 8

// startBudget gives a session start its own deadline. It must not inherit the
// poll loop's context: the CLI handshake outlives a single poll, and a start
// cancelled halfway leaves nothing to attach to.
func (b *Bot) startBudget(ctx context.Context) (context.Context, context.CancelFunc) {
	return context.WithTimeout(context.WithoutCancel(ctx), 45*time.Second)
}

func (b *Bot) listSessions(ctx context.Context, chatID int64) {
	metas := b.mgr.List()
	if len(metas) == 0 {
		b.say(ctx, chatID, "Nothing running. Start one with /new <path>.")
		return
	}
	bound := b.st.boundTo(chatID)
	var sb strings.Builder
	sb.WriteString("Running sessions:\n")
	for _, m := range metas {
		mark := " "
		if m.ID == bound {
			mark = "*"
		}
		fmt.Fprintf(&sb, "\n%s %s\n  %s (%s)", mark, m.ID, m.Cwd, m.State)
	}
	sb.WriteString("\n\nSwitch with /use <id>.")
	b.say(ctx, chatID, sb.String())
}

func (b *Bot) useSession(ctx context.Context, chatID int64, id string) {
	if id == "" {
		b.say(ctx, chatID, "Which one? /use <id>, or /sessions to list them.")
		return
	}
	sess, ok := b.mgr.Get(id)
	if !ok {
		b.say(ctx, chatID, "No session with that id.")
		return
	}
	b.bind(ctx, chatID, sess)
	b.say(ctx, chatID, "Now driving "+id+".")
}

func (b *Bot) status(ctx context.Context, chatID int64) {
	b.withSession(ctx, chatID, func(s *session.Session) {
		m := s.Meta()
		b.say(ctx, chatID, fmt.Sprintf("%s\n%s\n%s, on %s", m.ID, m.Cwd, m.State, m.CLI))
	})
}

func (b *Bot) endSession(ctx context.Context, chatID int64) {
	id := b.st.boundTo(chatID)
	if id == "" {
		b.say(ctx, chatID, "This chat is not driving a session.")
		return
	}
	b.stopWatching(chatID)
	b.mgr.Close(id)
	// The binding is kept, not dropped: it is what lets the next message in this
	// chat offer the session back instead of pretending it never existed.
	out := resumeOffer("Closed. The conversation is kept, so you can pick it up later.", id)
	b.sayWith(ctx, chatID, out.Text, out.Keyboard)
}

// offerModels shows the model choices as buttons. Switching by tapping beats
// remembering an alias, which is the whole reason these are buttons and not an
// argument to a command.
func (b *Bot) offerModels(ctx context.Context, chatID int64) {
	b.withSession(ctx, chatID, func(s *session.Session) {
		cur := s.Meta().Model
		rows := make([][]InlineButton, 0, len(ChatModels))
		for _, m := range ChatModels {
			label := m
			if strings.Contains(strings.ToLower(cur), m) {
				label = "* " + m // the one you are on, marked without colour
			}
			rows = append(rows, []InlineButton{{Text: label, Data: callbackData(CallbackModel, m)}})
		}
		b.sayWith(ctx, chatID, "Model for this session (now: "+cur+")", &InlineKeyboard{Rows: rows})
	})
}

// offerModes shows what will need your approval. The labels say what each mode does
// rather than naming it, because this is the setting most likely to strand a turn
// waiting on a tap nobody saw.
func (b *Bot) offerModes(ctx context.Context, chatID int64) {
	b.withSession(ctx, chatID, func(s *session.Session) {
		cur := s.Mode()
		rows := make([][]InlineButton, 0, len(ChatModes))
		for _, m := range ChatModes {
			label := m.Label
			if m.ID == cur {
				label = "* " + label
			}
			rows = append(rows, []InlineButton{{Text: label, Data: callbackData(CallbackMode, m.ID)}})
		}
		b.sayWith(ctx, chatID, "What needs your approval (now: "+cur+")", &InlineKeyboard{Rows: rows})
	})
}

func (b *Bot) applyModel(ctx context.Context, chatID int64, q *CallbackQuery, model string) {
	_ = b.mustAPI().AnswerCallback(ctx, q.ID, model)
	b.withSession(ctx, chatID, func(s *session.Session) {
		if err := s.SetModel(model); err != nil {
			b.say(ctx, chatID, "Could not switch model: "+err.Error())
			return
		}
		b.say(ctx, chatID, "Model is now "+model+".")
	})
}

func (b *Bot) applyMode(ctx context.Context, chatID int64, q *CallbackQuery, mode string) {
	_ = b.mustAPI().AnswerCallback(ctx, q.ID, mode)
	b.withSession(ctx, chatID, func(s *session.Session) {
		if err := s.SetPermissionMode(mode); err != nil {
			b.say(ctx, chatID, "Could not switch mode: "+err.Error())
			return
		}
		b.say(ctx, chatID, "Mode is now "+mode+".")
	})
}

// maxOutboundFile caps what leaves the machine in one message. Telegram allows far
// more, but a tailnet upload of tens of megabytes from a phone-driven chat is a
// worse experience than a clear refusal.
const maxOutboundFile = 12 << 20 // 12 MiB

// sendFileToChat answers /get: it sends a file from the session's directory into the
// chat, so the chart or screenshot the agent just wrote can actually be looked at.
//
// Why this is not gated on the detail policy: that policy guards INCIDENTAL spill --
// a config file the agent happened to read, a token a test echoed -- and a path you
// typed yourself is the opposite of incidental. What it IS gated on is location: the
// path is resolved inside the session's own directory and anything that escapes is
// refused, so a chat cannot reach for ~/.claude credentials or /etc no matter how
// the argument is written.
func (b *Bot) sendFileToChat(ctx context.Context, chatID int64, arg string) {
	rel := strings.TrimSpace(arg)
	if rel == "" {
		b.say(ctx, chatID, "Which file? Send /get <path>, relative to the session's folder.")
		return
	}
	b.withSession(ctx, chatID, func(s *session.Session) {
		path, err := resolveInside(s.Cwd, rel)
		if err != nil {
			b.say(ctx, chatID, err.Error())
			return
		}
		info, err := os.Stat(path)
		if err != nil {
			b.say(ctx, chatID, "No such file in this session's folder: "+rel)
			return
		}
		if info.IsDir() {
			b.say(ctx, chatID, rel+" is a folder, not a file.")
			return
		}
		if info.Size() > maxOutboundFile {
			b.say(ctx, chatID, fmt.Sprintf("%s is %d MiB; the limit for a chat is %d MiB.",
				rel, info.Size()>>20, maxOutboundFile>>20))
			return
		}
		data, err := os.ReadFile(path)
		if err != nil {
			b.say(ctx, chatID, "Could not read it: "+err.Error())
			return
		}
		if err := b.mustAPI().SendDocument(ctx, chatID, filepath.Base(path), data, rel); err != nil {
			b.say(ctx, chatID, "Could not send it: "+err.Error())
		}
	})
}

// resolveInside turns a chat-supplied path into an absolute one inside root, or
// refuses.
//
// The containment logic moved to internal/pathguard, which a shared session needs
// for exactly the same question about a tool call's arguments. This keeps the
// wording a chat should get: the guard's own errors are written for somebody
// driving a shared link, not somebody typing /get into Telegram.
func resolveInside(root, rel string) (string, error) {
	got, err := pathguard.Resolve(root, rel)
	switch {
	case errors.Is(err, pathguard.ErrNoRoot):
		return "", fmt.Errorf("this session has no folder to read from")
	case err != nil:
		return "", fmt.Errorf("that path is outside this session's folder, so it is not readable from a chat")
	}
	return got, nil
}

// fileRef is one thing to fetch out of a chat message.
type fileRef struct {
	id       string
	name     string
	mimeType string
}

// inboundFiles names the files worth pulling from a message. A photo arrives in
// several sizes ascending, so the last is the largest, and that is the one worth
// showing a model. A document is taken as sent, including an image sent "as a file"
// -- which Telegram does not recompress, so it keeps detail a photo would lose.
func inboundFiles(m *Message) []fileRef {
	var out []fileRef
	if n := len(m.Photo); n > 0 {
		big := m.Photo[n-1]
		out = append(out, fileRef{id: big.FileID, name: "photo.jpg", mimeType: "image/jpeg"})
	}
	if d := m.Document; d != nil {
		name := d.FileName
		if name == "" {
			name = "file"
		}
		out = append(out, fileRef{id: d.FileID, name: name, mimeType: d.MimeType})
	}
	return out
}

// promptWithFiles downloads what the chat sent and hands it to the session. A
// failure is reported into the chat rather than swallowed: someone who just sent a
// screenshot is owed an answer either way, and silence was the old behaviour.
func (b *Bot) promptWithFiles(ctx context.Context, chatID int64, caption string, refs []fileRef) {
	api, _ := b.client()
	if api == nil {
		return // no token configured; nothing to fetch with
	}
	files := make([]InboundFile, 0, len(refs))
	for _, r := range refs {
		f, err := api.GetFile(ctx, r.id)
		if err != nil {
			b.say(ctx, chatID, "Could not fetch that file: "+err.Error())
			return
		}
		data, err := api.DownloadFile(ctx, f.FilePath)
		if err != nil {
			b.say(ctx, chatID, "Could not download that file: "+err.Error())
			return
		}
		files = append(files, InboundFile{Name: r.name, MediaType: r.mimeType, Data: data})
	}
	b.withSession(ctx, chatID, func(s *session.Session) {
		if err := b.mgr.SendFiles(s, caption, files); err != nil {
			b.say(ctx, chatID, "Could not send it: "+err.Error())
		}
	})
}

func (b *Bot) prompt(ctx context.Context, chatID int64, text string) {
	if strings.TrimSpace(text) == "" {
		return
	}
	b.withSession(ctx, chatID, func(s *session.Session) {
		if err := s.Prompt(text, nil, nil); err != nil {
			b.say(ctx, chatID, "Could not send it: "+err.Error())
			return
		}
		// The typing indicator is not raised here. It follows the session's
		// state, so a turn started from the app shows in the chat too, and a
		// prompt that only queued behind a running turn does not claim to have
		// started one.
	})
}

// withSession runs fn against the chat's session, or explains why it cannot.
//
// "Cannot" has two shapes and they deserve different answers. A chat that never
// had a session needs to start one. A chat whose session was closed (here, or in
// the app, which is the common case) has a conversation sitting on disk, and
// telling it to start a fresh one would throw that away.
func (b *Bot) withSession(ctx context.Context, chatID int64, fn func(*session.Session)) {
	if sess, ok := b.current(chatID); ok {
		fn(sess)
		return
	}
	if id := b.st.boundTo(chatID); id != "" {
		out := resumeOffer("That session is closed. Bring it back:", id)
		b.sayWith(ctx, chatID, out.Text, out.Keyboard)
		return
	}
	b.say(ctx, chatID, "No session yet. Start one with /new <path>, or /resume to pick up an old one.")
}

// current resolves the chat's bound session if it is still running.
//
// A dead binding is deliberately left in place rather than cleared: it is the
// only record of which conversation this chat was having, and that is exactly
// what makes it resumable. current() reports "not live", not "not known".
func (b *Bot) current(chatID int64) (*session.Session, bool) {
	id := b.st.boundTo(chatID)
	if id == "" {
		return nil, false
	}
	return b.mgr.Get(id)
}

// --- event pump ---

// bind points a chat at a session and starts streaming that session's events
// into the chat.
func (b *Bot) bind(ctx context.Context, chatID int64, sess *session.Session) {
	b.st.bind(chatID, sess.Meta().ID)
	b.watch(ctx, chatID, sess)
}

// resumeWatchers re-attaches every chat that was driving a session before the
// process restarted.
func (b *Bot) resumeWatchers(ctx context.Context) {
	b.st.mu.Lock()
	bound := make(map[string]string, len(b.st.Bound))
	for k, v := range b.st.Bound {
		bound[k] = v
	}
	b.st.mu.Unlock()

	for chatKey, sessionID := range bound {
		sess, ok := b.mgr.Get(sessionID)
		if !ok {
			continue
		}
		var chatID int64
		if _, err := fmt.Sscanf(chatKey, "%d", &chatID); err != nil {
			continue
		}
		b.watch(ctx, chatID, sess)
	}
}

// watch pumps one session's events into one chat until the chat rebinds, the
// session ends, or the process stops.
func (b *Bot) watch(parent context.Context, chatID int64, sess *session.Session) {
	b.stopWatching(chatID)

	ctx, cancel := context.WithCancel(parent)
	b.mu.Lock()
	b.watchers[chatID] = cancel
	b.mu.Unlock()

	// Attach from the live edge: a chat joining a session mid-flight wants what
	// happens next, not a replay of everything it missed.
	hello, _, sub := sess.Attach(^uint64(0))
	_ = hello

	sessionID := sess.Meta().ID
	go func() {
		defer sess.Detach(sub)
		reply := newStream(b.mustAPI(), chatID)
		typing := newTypist(b.mustAPI(), chatID)
		// A draft expires in about thirty seconds, and a turn can think for
		// longer than that without writing a word. The heartbeat that keeps the
		// typing bubble up keeps the preview alive too, so a long answer shows
		// something while it is being written instead of only once it lands.
		typing.keepAlive = reply.Refresh
		defer typing.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case ev, open := <-sub.Events():
				if !open {
					// The session ended, usually because it was closed in the
					// app. Say so with the way back, or the chat is left holding
					// a conversation it cannot reach.
					if b.st.boundTo(chatID) == sessionID {
						out := resumeOffer("That session ended. Bring it back:", sessionID)
						b.sayWith(ctx, chatID, out.Text, out.Keyboard)
					}
					return
				}
				b.dispatchEvent(ctx, chatID, reply, typing, ev)
			}
		}
	}()
}

// dispatchEvent turns one session event into chat output. Assistant prose grows
// the current reply message; everything else is its own message.
func (b *Bot) dispatchEvent(ctx context.Context, chatID int64, reply *stream, typing *typist, ev session.AppEvent) {
	switch ev.T {
	case session.EvDelta:
		reply.Append(ctx, ev.Text)
		return
	case session.EvState:
		// The indicator tracks the session, not the chat: it comes up while a
		// turn runs and drops the moment the session goes idle or stops to ask
		// permission, which is exactly when it would be a lie.
		if ev.State == session.StateRunning {
			typing.Start(ctx)
		} else {
			typing.Stop()
		}
		return
	case session.EvAssistant:
		b.charts.note(ev)
	case session.EvToolResult:
		if table, ok := b.charts.answer(ev); ok {
			// Into the reply, where the chart sits in the app, rather than as a
			// message of its own that would land above the prose still streaming.
			if table != "" {
				reply.Append(ctx, "\n\n"+table+"\n\n")
			}
			return
		}
	case session.EvResult:
		// The turn is over: stop pretending to type, then land the reply before
		// reporting how it went.
		typing.Stop()
		_ = reply.Flush(ctx)
		reply.Reset()
	}

	out, ok := RenderEvent(ev, b.policy())
	if !ok {
		return
	}
	if out.Stream {
		// The complete assistant message. Deltas may already have painted it,
		// so this only matters when they did not arrive.
		if !reply.Active() {
			reply.Append(ctx, out.Text)
			_ = reply.Flush(ctx)
			reply.Reset()
		}
		return
	}
	b.sayWith(ctx, chatID, out.Text, out.Keyboard)
}

func (b *Bot) stopWatching(chatID int64) {
	b.mu.Lock()
	if cancel, ok := b.watchers[chatID]; ok {
		cancel()
		delete(b.watchers, chatID)
	}
	b.mu.Unlock()
}

// --- helpers ---

func (b *Bot) say(ctx context.Context, chatID int64, text string) {
	b.sayWith(ctx, chatID, text, nil)
}

func (b *Bot) sayWith(ctx context.Context, chatID int64, text string, kb *InlineKeyboard) {
	if text == "" {
		return
	}
	var opts *SendOptions
	if kb != nil {
		opts = &SendOptions{Keyboard: kb}
	}
	// Send on a context that survives the caller: a message explaining that
	// something failed must not be cancelled by the same failure.
	sendCtx, cancel := context.WithTimeout(context.WithoutCancel(ctx), 20*time.Second)
	defer cancel()
	if _, err := b.mustAPI().Send(sendCtx, chatID, text, opts); err != nil && !errors.Is(err, context.Canceled) {
		log.Printf("telegram: send to %d failed: %v", chatID, err)
	}
}
