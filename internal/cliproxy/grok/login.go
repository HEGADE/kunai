package grok

// Signing in to Grok from the app, with no grok CLI and no sidecar.
//
// xAI signs a CLI in with the OAuth device flow (RFC 8628): kunai asks for a
// code, the person opens xAI's page in their own browser and approves it, and
// kunai polls the token endpoint until the approval lands. Nothing is pasted
// back and nothing listens on a local port, so this works the same whether the
// browser is on this machine or on a phone.
//
// The login is written in the grok CLI's own shape ({"<issuer>::<sub>": {key,
// refresh_token, expires_at, oidc_issuer, oidc_client_id}}), because that is
// the shape the token manager can REFRESH: it carries the issuer the refresh is
// sent to. An access token alone lasts about an hour.

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

// The public client the grok CLI signs in with, and what it asks for.
const (
	Issuer       = "https://auth.x.ai"
	LoginClient  = "b1a00492-073a-47ea-816f-4c329264a828"
	loginScope   = "openid profile email offline_access grok-cli:access api:access"
	deviceGrant  = "urn:ietf:params:oauth:grant-type:device_code"
	pollDefault  = 5 * time.Second
	loginTimeout = 30 * time.Minute
)

// discoveryURL is a var so a test can point the whole flow at a stub.
var discoveryURL = Issuer + "/.well-known/openid-configuration"

// LoginFlow is one sign-in in progress.
type LoginFlow struct {
	// URL is the page to open; it carries the code when xAI offers that.
	URL string
	// Code is the code the page asks for, shown in case the link drops it.
	Code string

	saveDir string
	httpc   *http.Client
	cancel  context.CancelFunc

	mu    sync.Mutex
	done  bool
	err   error
	saved string
	wait  chan struct{}
}

// StartLogin asks xAI for a device code and starts waiting for its approval.
// The login is saved into saveDir once approved.
func StartLogin(saveDir string) (*LoginFlow, error) { return startLogin(saveDir, pollDefault) }

// startLogin is StartLogin with the shortest wait between polls, which only a
// test shortens.
func startLogin(saveDir string, minPoll time.Duration) (*LoginFlow, error) {
	httpc := &http.Client{Timeout: 30 * time.Second}
	ctx, cancel := context.WithTimeout(context.Background(), loginTimeout)
	deviceURL, tokenURL, err := discover(ctx, httpc)
	if err != nil {
		cancel()
		return nil, err
	}
	var dc struct {
		DeviceCode              string `json:"device_code"`
		UserCode                string `json:"user_code"`
		VerificationURI         string `json:"verification_uri"`
		VerificationURIComplete string `json:"verification_uri_complete"`
		ExpiresIn               int    `json:"expires_in"`
		Interval                int    `json:"interval"`
	}
	form := url.Values{"client_id": {LoginClient}, "scope": {loginScope}}
	if err := postForm(ctx, httpc, deviceURL, form, &dc); err != nil {
		cancel()
		return nil, fmt.Errorf("could not start the Grok sign-in: %w", err)
	}
	link := firstNonEmpty(dc.VerificationURIComplete, dc.VerificationURI)
	if dc.DeviceCode == "" || link == "" {
		cancel()
		return nil, errors.New("could not start the Grok sign-in: xAI sent no code")
	}
	if dc.ExpiresIn > 0 {
		ctx, cancel = context.WithTimeout(ctx, time.Duration(dc.ExpiresIn)*time.Second)
	}
	f := &LoginFlow{URL: link, Code: dc.UserCode, saveDir: saveDir, httpc: httpc, cancel: cancel, wait: make(chan struct{})}
	interval := time.Duration(dc.Interval) * time.Second
	if interval < minPoll {
		interval = minPoll
	}
	go f.poll(ctx, tokenURL, dc.DeviceCode, interval, minPoll)
	return f, nil
}

// poll waits for the approval and saves the login it brings.
func (f *LoginFlow) poll(ctx context.Context, tokenURL, deviceCode string, interval, step time.Duration) {
	form := url.Values{"grant_type": {deviceGrant}, "device_code": {deviceCode}, "client_id": {LoginClient}}
	for {
		select {
		case <-ctx.Done():
			if errors.Is(ctx.Err(), context.DeadlineExceeded) {
				f.settle(errors.New("the Grok sign-in code expired; start again"))
			} else {
				f.settle(errors.New("the Grok sign-in was cancelled"))
			}
			return
		case <-time.After(interval):
		}
		var tok tokenReply
		err := postForm(ctx, f.httpc, tokenURL, form, &tok)
		switch {
		case tok.Error == "authorization_pending":
			continue
		case tok.Error == "slow_down":
			interval += step
			continue
		case tok.Error == "access_denied":
			f.settle(errors.New("the Grok sign-in was declined"))
			return
		case tok.Error == "expired_token":
			f.settle(errors.New("the Grok sign-in code expired; start again"))
			return
		case tok.Error != "":
			f.settle(fmt.Errorf("the Grok sign-in failed: %s", firstNonEmpty(tok.Description, tok.Error)))
			return
		case err != nil:
			if ctx.Err() != nil {
				continue // the select above reports why
			}
			continue // a blip; the next poll retries
		case tok.AccessToken == "":
			f.settle(errors.New("the Grok sign-in finished without a token"))
			return
		}
		f.settle(f.save(tok))
		return
	}
}

// save writes the login in the grok CLI's shape, 0600.
func (f *LoginFlow) save(tok tokenReply) error {
	sub, email := identity(tok.IDToken)
	slug := sanitize(firstNonEmpty(email, sub))
	if slug == "" {
		slug = "account"
	}
	exp := time.Now().Add(time.Hour)
	if tok.ExpiresIn > 0 {
		exp = time.Now().Add(time.Duration(tok.ExpiresIn) * time.Second)
	}
	entry := authEntry{
		Key:          tok.AccessToken,
		RefreshToken: tok.RefreshToken,
		ExpiresAt:    exp.UTC().Format(time.RFC3339Nano),
		OIDCIssuer:   Issuer,
		OIDCClientID: LoginClient,
	}
	b, err := json.MarshalIndent(map[string]authEntry{Issuer + "::" + firstNonEmpty(sub, slug): entry}, "", "  ")
	if err != nil {
		return err
	}
	if err := os.MkdirAll(f.saveDir, 0o700); err != nil {
		return err
	}
	path := filepath.Join(f.saveDir, "grok-"+slug+".json")
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, b, 0o600); err != nil {
		return err
	}
	if err := os.Rename(tmp, path); err != nil {
		return err
	}
	// A manager already holding this path read the previous login; drop it so
	// the next call reads the one just written.
	forget(path)
	f.mu.Lock()
	f.saved = path
	f.mu.Unlock()
	return nil
}

func (f *LoginFlow) settle(err error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	if f.done {
		return
	}
	f.done, f.err = true, err
	close(f.wait)
	f.cancel()
}

// Status reports whether the sign-in has ended, and how.
func (f *LoginFlow) Status() (bool, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.done, f.err
}

// Wait blocks until the sign-in ends or ctx does.
func (f *LoginFlow) Wait(ctx context.Context) error {
	select {
	case <-f.wait:
		_, err := f.Status()
		return err
	case <-ctx.Done():
		return errors.New("still waiting for you to approve the sign-in in your browser")
	}
}

// Saved is the file the login went into, "" until it has.
func (f *LoginFlow) Saved() string {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.saved
}

// Cancel abandons the sign-in.
func (f *LoginFlow) Cancel() { f.cancel() }

type tokenReply struct {
	Error        string `json:"error"`
	Description  string `json:"error_description"`
	AccessToken  string `json:"access_token"`
	RefreshToken string `json:"refresh_token"`
	IDToken      string `json:"id_token"`
	ExpiresIn    int    `json:"expires_in"`
}

// discover reads the device and token endpoints from xAI's OIDC document and
// refuses any that are not https on x.ai, since the token endpoint is where a
// login's secrets are sent.
func discover(ctx context.Context, httpc *http.Client) (device, token string, err error) {
	req, _ := http.NewRequestWithContext(ctx, http.MethodGet, discoveryURL, nil)
	req.Header.Set("Accept", "application/json")
	resp, err := httpc.Do(req)
	if err != nil {
		return "", "", fmt.Errorf("could not reach xAI to sign in: %w", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", "", fmt.Errorf("xAI sign-in discovery answered HTTP %d", resp.StatusCode)
	}
	var d struct {
		Device string `json:"device_authorization_endpoint"`
		Token  string `json:"token_endpoint"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 1<<20)).Decode(&d); err != nil {
		return "", "", fmt.Errorf("xAI sign-in discovery: %w", err)
	}
	for _, u := range []string{d.Device, d.Token} {
		if !onXAI(u) {
			return "", "", fmt.Errorf("xAI sign-in discovery named an endpoint off x.ai: %q", u)
		}
	}
	return d.Device, d.Token, nil
}

// onXAI is true for an https URL on x.ai or a subdomain of it. allowHost lets
// a test admit its stub server.
func onXAI(raw string) bool {
	u, err := url.Parse(strings.TrimSpace(raw))
	if err != nil || u.Host == "" {
		return false
	}
	host := strings.ToLower(u.Hostname())
	if allowHost != "" && u.Host == allowHost {
		return true
	}
	return u.Scheme == "https" && (host == "x.ai" || strings.HasSuffix(host, ".x.ai"))
}

var allowHost string

// postForm posts a form and decodes the JSON answer into out. An OAuth error
// answer (HTTP 400 with an "error" field) decodes too, and is not an error
// here: the caller reads the field.
func postForm(ctx context.Context, httpc *http.Client, endpoint string, form url.Values, out any) error {
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint, strings.NewReader(form.Encode()))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	req.Header.Set("Accept", "application/json")
	resp, err := httpc.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	body, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err := json.Unmarshal(body, out); err != nil {
		return fmt.Errorf("HTTP %d: unreadable answer", resp.StatusCode)
	}
	if resp.StatusCode != http.StatusOK && resp.StatusCode != http.StatusBadRequest {
		return fmt.Errorf("HTTP %d", resp.StatusCode)
	}
	return nil
}

// identity reads the subject and email out of an id token's claims. The token
// is not verified: it names the file, and nothing is trusted on its say-so.
func identity(idToken string) (sub, email string) {
	parts := strings.Split(idToken, ".")
	if len(parts) < 2 {
		return "", ""
	}
	raw, err := base64.RawURLEncoding.DecodeString(strings.TrimRight(parts[1], "="))
	if err != nil {
		return "", ""
	}
	var c struct {
		Sub   string `json:"sub"`
		Email string `json:"email"`
	}
	_ = json.Unmarshal(raw, &c)
	return strings.TrimSpace(c.Sub), strings.TrimSpace(c.Email)
}

func sanitize(s string) string {
	var b strings.Builder
	for _, r := range strings.ToLower(s) {
		switch {
		case r >= 'a' && r <= 'z', r >= '0' && r <= '9', r == '-', r == '_':
			b.WriteRune(r)
		case r == '@' || r == '.':
			b.WriteRune('-')
		}
	}
	out := strings.Trim(b.String(), "-")
	if len(out) > 60 {
		out = out[:60]
	}
	return out
}

func firstNonEmpty(v ...string) string {
	for _, s := range v {
		if s = strings.TrimSpace(s); s != "" {
			return s
		}
	}
	return ""
}
