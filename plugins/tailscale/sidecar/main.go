// taji-tailscale joins the user's tailnet as machine `taji` (tsnet) and serves Tailscale Funnel on :443, forwarding
// what the internet may reach to the kernel's second listener. Go's net/http is the parser the internet meets; the
// kernel hears only what this forwards.
//
//	taji-tailscale --dir <state dir>/tailscale --to 127.0.0.1:<port> --offline <offline.html>
//
// stdout, one JSON object a line, each sent once per change of the status polled each second (tsnet's log is stderr's,
// never a line holding a URL):
//
//	{"auth":url}                                  sign-in needed: open url
//	{"consent":url}                               the tailnet's HTTPS or `funnel` attribute is off: open url
//	{"resolving":host}                            serving; waiting for host to answer from the internet (host
//	                                              empty while the tailnet's grant reaches the node)
//	{"up":{"host","login","expires_utc"}}         answering; expires_utc in UTC seconds, null when key expiry is off
//	{"failed":{"word","say"}}                     signed_out (logged out, key expired), unapproved (the tailnet's
//	                                              admin must approve the machine), not_allowed (the tailnet's admin
//	                                              must allow Funnel: say is Tailscale's text), unanswered (still
//	                                              resolving 10 minutes after the first resolving, then silent), lost
//	                                              (answered, then missed 3 probes a minute apart), broken
//
// After `lost` or `broken` it closes the node and exits 1, so the kernel's supervisor counts the exit and starts it
// again after its delay.
//
// A first ACME order that comes back invalid is retried by tsnet, so a slow certificate is `resolving` until that bound.
//
// stdin, one command a line: `logout` logs the node out and exits 0; `quit`, or EOF (the kernel died), exits 0.
//
// The first end, asked or not, closes the node and chooses the exit code once tsnet's Close has returned: the close ends
// Serve and fails the status poll, and those are neither sent nor an exit of their own.
//
// Served: without a token, only GET / (302 to /app/, the Unlock page), GET /app/pair, /app/, /app/assets/*, /app/sw.js,
// /app/offline.html, /app/manifest.webmanifest, /app/frame/kit.css, /app/icon-*.png, a symbol's
// /app/logo/<category>/<SYMBOL>, a keyed GET /plugin/<id>/(frame|mark|ui/<file>) (one 64-hex `key` query word), and
// POST /verb/remote/challenge, /verb/remote/pair/options, /verb/remote/pair, /app/token (body at most 64 KiB, else
// 413; at most 30 POSTs a minute per source, else 429). A request carrying one x-taji-token goes through on any path
// (body at most 1 MiB), as does a websocket upgrade on /ws/*: the kernel judges the token, or the socket's first
// message. More than one x-taji-token is an empty 400, since Go reads the first and the kernel the last. Anything else
// is an empty 404.
// What is forwarded, upgrades included, is at most 16 at once per source and 256 in all, else an empty 429, counted
// apart for requests with a token or a frame key and without. A source is an IPv4 address or an IPv6 /48.
// Funnel's listener offers h2 then http/1.1, and every limit above counts requests, not connections: under HTTP/2 a
// request is a stream, and one connection's streams share its source's 16. A browser opens a websocket as an
// HTTP/1.1 Upgrade, since Go's h2 server leaves extended CONNECT (RFC 8441) off.
// MaxHeaderBytes is 16 KiB: HTTP/1.1 reads 4 KiB past it before its 431, so headers get 20 KiB in all, and HTTP/2
// advertises 16 KiB + 320 bytes as its header list size, counting 32 bytes a field. A body is read within 30 s of the
// request's arrival, and the kernel's answer written within 120 s of its start, so neither a slow body nor a slow
// reader can hold a kernel connection; under HTTP/2 the first resets the stream and the second also closes a
// connection whose socket takes no byte for 120 s. The wait for the kernel is not bounded (POST /verb/channels/link
// waits for a scan). The kernel not answering is the --offline page, 503. ReadHeaderTimeout (10 s) is HTTP/1.1's: an
// HTTP/2 connection holding no stream, a trickled header block included, is closed by IdleTimeout (120 s).
//
// Every forwarded request carries x-taji-source: <ip> and x-taji-via: internet|tailnet, set here after deleting any
// the client sent: internet is a Funnel connection, its original address; tailnet is any other, its remote address.
// The ip is whole, not the /48 key.
package main

import (
	"bufio"
	"context"
	"crypto/tls"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/http/httputil"
	"net/netip"
	"net/url"
	"os"
	"path"
	"regexp"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"tailscale.com/client/local"
	"tailscale.com/ipn"
	"tailscale.com/ipn/ipnstate"
	"tailscale.com/logtail"
	"tailscale.com/tailcfg"
	"tailscale.com/tsnet"
)

const (
	tokenlessBody  = 64 << 10
	tokenedBody    = 1 << 20
	postsPerSource = 30
	openPerSource  = 16
	openInAll      = 256
)

// resolveFor bounds the wait for the name to answer, from the first `resolving` of this process: 6 s to over 5 min
// measured, so past it something blocks it (DoH to Cloudflare or Funnel, say).
const resolveFor = 10 * time.Minute

// readFor bounds reading a body from the request's arrival, writeFor writing the kernel's answer from its start;
// vars for the tests.
var readFor, writeFor = 30 * time.Second, 120 * time.Second

// lostAfter is how many probes in a row, a minute apart, a name that answered may miss before `failed` lost, on which
// the sidecar exits to be started again: a node could lose Funnel with its status green until a restart (Tailscale issue
// 21114, fixed on Tailscale's servers 2026-11-02). It stays: a node still cannot see its own Funnel registration.
const lostAfter = 3

// dohURL, probePort, and probeTLS are the DoH endpoint and HTTPS probe's port and TLS config; vars for the tests.
var (
	dohURL    = "https://cloudflare-dns.com/dns-query"
	probePort = "443"
	probeTLS  *tls.Config
)

// funnelProtos is the ALPN the Funnel listener offers.
var funnelProtos = []string{"h2", "http/1.1"}

func main() {
	dir := flag.String("dir", "", "tsnet's state directory")
	to := flag.String("to", "", "the kernel's second listener, host:port")
	offlinePath := flag.String("offline", "", "the page served while the kernel does not answer")
	flag.Parse()
	out := &emitter{w: os.Stdout, log: os.Stderr, exit: os.Exit}
	offline, err := os.ReadFile(*offlinePath)
	if err != nil {
		out.fatal(err)
	}
	// tsnet uploads its log to Tailscale unless told not to; it stays on disk in --dir.
	logtail.Disable()
	ts := node(*dir, os.Stderr)
	out.node = ts
	if err := ts.Start(); err != nil {
		out.fatal(err)
	}
	lc, err := ts.LocalClient()
	if err != nil {
		out.fatal(err)
	}
	go commands(lc, out)
	a := &arm{ts: ts, lc: lc, out: out, now: time.Now, srv: server(handler(&url.URL{Scheme: "http", Host: *to}, offline, time.Now))}
	ctx := context.Background()
	for ; ; time.Sleep(time.Second) {
		out.report(a.bound(a.step(ctx)))
	}
}

// node is tsnet's server over dir, its own log lines on stderr but for one holding a URL: while signed out it logs its
// sign-in URL every 5 s, which signs `taji` into whoever opens it first. The URL reaches the kernel as `auth` alone.
func node(dir string, stderr io.Writer) *tsnet.Server {
	l := log.New(stderr, "", log.LstdFlags)
	return &tsnet.Server{Dir: dir, Hostname: "taji", UserLogf: func(format string, args ...any) {
		if line := fmt.Sprintf(format, args...); !strings.Contains(line, "://") {
			l.Print(line)
		}
	}}
}

// ends is whether ev ends this process, non-zero: `lost` and `broken` are a node to start again.
func ends(ev event) bool {
	f, ok := ev["failed"].(failure)
	return ok && (f.Word == "lost" || f.Word == "broken")
}

func commands(lc *local.Client, out *emitter) {
	in := bufio.NewScanner(os.Stdin)
	for in.Scan() {
		switch in.Text() {
		case "logout":
			if err := lc.Logout(context.Background()); err != nil {
				out.fatal(err)
			}
			out.shut(0)
		case "quit":
			out.shut(0)
		default:
			fmt.Fprintf(os.Stderr, "taji-tailscale: unknown command %q\n", in.Text())
		}
	}
	out.shut(0)
}

type event map[string]any

type failure struct {
	Word string `json:"word"`
	Say  string `json:"say"`
}

type reached struct {
	Host       string `json:"host"`
	Login      string `json:"login"`
	ExpiresUTC *int64 `json:"expires_utc"`
}

func failed(word, say string) event { return event{"failed": failure{word, say}} }

type emitter struct {
	mu sync.Mutex
	w  io.Writer
	// log is the sidecar's stderr, its log under the kernel's supervisor: a failure's sentence outlives the restart it
	// causes there.
	log  io.Writer
	last string
	// node is closed before exit ends the process; closing is set once shut has begun, and nothing is sent after.
	node    io.Closer
	exit    func(int)
	closing atomic.Bool
}

// send writes ev unless it is nil, the line last sent, or the node is closing.
func (e *emitter) send(ev event) {
	if ev == nil {
		return
	}
	line, _ := json.Marshal(ev)
	e.mu.Lock()
	defer e.mu.Unlock()
	if e.closing.Load() || string(line) == e.last {
		return
	}
	e.last = string(line)
	fmt.Fprintf(e.w, "%s\n", line)
	if f, ok := ev["failed"].(failure); ok && e.log != nil {
		fmt.Fprintf(e.log, "taji: %s: %s\n", f.Word, f.Say)
	}
}

func (e *emitter) fatal(err error) {
	e.send(failed("broken", err.Error()))
	e.shut(1)
}

// report sends ev, and ends the process after one that ends it: the kernel's supervisor counts an exit it did not ask
// for and owes the next start its delay.
func (e *emitter) report(ev event) {
	e.send(ev)
	if ends(ev) {
		e.shut(1)
	}
}

// shut closes the node and exits code, the first call alone: closing the node ends Serve and fails the status poll,
// and tsnet's second Close returns at once, so a later call waits for the first's exit.
func (e *emitter) shut(code int) {
	if !e.closing.CompareAndSwap(false, true) {
		select {}
	}
	if e.node != nil {
		e.node.Close()
	}
	e.exit(code)
}

// arm walks the node from sign-in to answering from the internet, one status poll a step.
type arm struct {
	ts  *tsnet.Server
	lc  *local.Client
	out *emitter
	srv *http.Server
	// asked is QueryFeature("funnel")'s answer while it asks a press, so the press's page is asked once.
	asked   *tailcfg.QueryFeatureResponse
	serving bool
	public  bool
	ran     bool
	now     func() time.Time
	// resolving is when this process first sent `resolving`; unanswered whether it has failed the wait.
	resolving  time.Time
	unanswered bool
	// probed is when a probe last asked; misses how many in a row a name that answered has missed since.
	probed time.Time
	misses int
}

// bound is ev, but a `resolving` resolveFor past the first is `failed` unanswered, once, and nothing after.
func (a *arm) bound(ev event) event {
	host, waiting := ev["resolving"].(string)
	if !waiting {
		return ev
	}
	t := a.now()
	if a.resolving.IsZero() {
		a.resolving = t
	}
	if t.Sub(a.resolving) < resolveFor {
		return ev
	}
	if a.unanswered {
		return nil
	}
	a.unanswered = true
	if host == "" {
		host = "taji"
	}
	return failed("unanswered", host+" did not answer from the internet")
}

func (a *arm) step(ctx context.Context) event {
	st, err := a.lc.StatusWithoutPeers(ctx)
	if err != nil {
		return failed("broken", err.Error())
	}
	if st.BackendState != ipn.Running.String() {
		return signIn(st, a.ran)
	}
	a.ran = true
	if len(st.CertDomains) == 0 || ipn.NodeCanFunnel(st.Self) != nil {
		if a.asked == nil {
			if a.asked, err = a.lc.QueryFeature(ctx, "funnel"); err != nil {
				return failed("broken", err.Error())
			}
		}
		ev := consent(a.asked)
		if _, waiting := ev["resolving"]; waiting {
			// Granted but not yet on the node: ask again next poll, as the grant may still want a press.
			a.asked = nil
		}
		return ev
	}
	a.asked = nil
	host := st.CertDomains[0]
	if !a.serving {
		ln, err := a.ts.ListenFunnel("tcp", ":443", tsnet.FunnelTLSConfig(&tls.Config{GetCertificate: a.lc.GetCertificate, NextProtos: funnelProtos}))
		if err != nil {
			return failed("broken", err.Error())
		}
		a.serving = true
		go func() { a.out.fatal(a.srv.Serve(ln)) }()
	}
	if !a.public {
		if a.public = a.probe(ctx, host); !a.public {
			return event{"resolving": host}
		}
	} else if ev := a.watch(ctx, host); ev != nil {
		return ev
	}
	return up(st, host)
}

// probe is whether host answers from the internet, asked when due.
func (a *arm) probe(ctx context.Context, host string) bool {
	return a.due() && answers(ctx, host)
}

// due is whether a probe asks now: each poll while the wait is bounded, else once a minute, so a network that blocks
// the probe is not asked every second for as long as Taji serves.
func (a *arm) due() bool {
	t := a.now()
	if (a.unanswered || a.public) && t.Sub(a.probed) < time.Minute {
		return false
	}
	a.probed = t
	return true
}

// watch is nil while host answers, probed once a minute, and `failed` lost once it misses lostAfter in a row.
func (a *arm) watch(ctx context.Context, host string) event {
	if !a.due() {
		return nil
	}
	switch reach(ctx, host) {
	case answered:
		a.misses = 0
	case missed:
		if a.misses++; a.misses >= lostAfter {
			return failed("lost", host+" stopped answering from the internet")
		}
	}
	return nil
}

// signIn is the event while the node is not running; nil while it starts. ran is whether it ran in this process.
func signIn(st *ipnstate.Status, ran bool) event {
	needsLogin := st.BackendState == ipn.NeedsLogin.String()
	switch {
	case needsLogin && st.AuthURL != "":
		return event{"auth": st.AuthURL}
	case st.Self != nil && st.Self.Expired:
		return failed("signed_out", "the machine's key expired")
	case needsLogin && ran:
		return failed("signed_out", "logged out")
	case st.BackendState == ipn.NeedsMachineAuth.String():
		return failed("unapproved", "the tailnet's admin must approve the machine taji")
	}
	return nil
}

// consent is the event for QueryFeature("funnel")'s answer; resolving once nothing is left to press, the grant on its way.
func consent(q *tailcfg.QueryFeatureResponse) event {
	switch {
	case q.URL != "":
		return event{"consent": q.URL}
	case q.Text != "":
		return failed("not_allowed", q.Text)
	}
	return event{"resolving": ""}
}

func up(st *ipnstate.Status, host string) event {
	r := reached{Host: host, Login: st.User[st.Self.UserID].LoginName}
	if t := st.Self.KeyExpiry; t != nil {
		s := t.Unix()
		r.ExpiresUTC = &s
	}
	return event{"up": r}
}

// answers is whether host answers HTTPS from the internet: resolved over Cloudflare's DoH, not the system resolver
// (whose MagicDNS would give the tailnet address).
func answers(ctx context.Context, host string) bool {
	return reach(ctx, host) == answered
}

// verdict is what a probe learned of host: unheard when the resolver itself did not answer (a network that blocks
// Cloudflare says nothing of the name), missed when it answered but host did not.
type verdict int

const (
	unheard verdict = iota
	missed
	answered
)

func reach(ctx context.Context, host string) verdict {
	ctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	addrs, heard := resolveDoH(ctx, host)
	if !heard {
		return unheard
	}
	for _, addr := range addrs {
		c := &http.Client{
			Transport: &http.Transport{
				TLSClientConfig: probeTLS,
				DialContext: func(ctx context.Context, network, _ string) (net.Conn, error) {
					return (&net.Dialer{}).DialContext(ctx, network, net.JoinHostPort(addr, probePort))
				},
			},
			CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
		}
		req, _ := http.NewRequestWithContext(ctx, http.MethodGet, "https://"+host+"/", nil)
		if res, err := c.Do(req); err == nil {
			res.Body.Close()
			return answered
		}
	}
	return missed
}

// resolveDoH is host's addresses, and whether the resolver answered at all.
func resolveDoH(ctx context.Context, host string) (addrs []string, heard bool) {
	tr := &http.Transport{TLSClientConfig: probeTLS}
	defer tr.CloseIdleConnections()
	c := &http.Client{Transport: tr}
	for _, qtype := range []string{"A", "AAAA"} {
		u := dohURL + "?name=" + url.QueryEscape(host) + "&type=" + qtype
		req, err := http.NewRequestWithContext(ctx, http.MethodGet, u, nil)
		if err != nil {
			continue
		}
		req.Header.Set("accept", "application/dns-json")
		res, err := c.Do(req)
		if err != nil {
			continue
		}
		var body struct {
			Status int
			Answer []struct {
				Type int    `json:"type"`
				Data string `json:"data"`
			}
		}
		// NXDOMAIN (3) is an answer too, the name gone; SERVFAIL and the rest are the resolver failing.
		ok := res.StatusCode == http.StatusOK && json.NewDecoder(res.Body).Decode(&body) == nil &&
			(body.Status == 0 || body.Status == 3)
		res.Body.Close()
		if !ok {
			continue
		}
		heard = true
		for _, a := range body.Answer {
			if a.Type == 1 || a.Type == 28 {
				if _, err := netip.ParseAddr(a.Data); err == nil {
					addrs = append(addrs, a.Data)
				}
			}
		}
	}
	return addrs, heard
}

type sourceKey struct{}

// originKey carries the connection as the kernel hears it: x-taji-source and x-taji-via.
type originKey struct{}

type origin struct{ ip, via string }

func server(h http.Handler) *http.Server {
	return &http.Server{
		Handler:           h,
		ReadHeaderTimeout: 10 * time.Second,
		MaxHeaderBytes:    16 << 10,
		IdleTimeout:       120 * time.Second,
		// Go's default is no bound: a client that stops reading its socket blocks the connection's one writer, which a
		// stream's own deadline cannot reach.
		HTTP2: &http.HTTP2Config{WriteByteTimeout: writeFor},
		ConnContext: func(ctx context.Context, c net.Conn) context.Context {
			ip, via := peer(c)
			ctx = context.WithValue(ctx, originKey{}, origin{ip.String(), via})
			return context.WithValue(ctx, sourceKey{}, key(ip))
		},
	}
}

type controllerKey struct{}

// deadlines bounds reading r's body to readFor and hands the proxy, in r's context, the controller its ModifyResponse
// bounds the answer's writing with. A request with no body gets no read deadline: Go's background read, which watches
// for the client hanging up, would time out on it and cancel a long wait. Go clears a body's read deadline itself
// when the body ends, as it starts that read.
func deadlines(w http.ResponseWriter, r *http.Request) *http.Request {
	rc := http.NewResponseController(w)
	// Under HTTP/1.1 a write deadline outlives its request on a kept-alive connection.
	rc.SetWriteDeadline(time.Time{})
	if r.ContentLength != 0 && !isUpgrade(r) {
		rc.SetReadDeadline(time.Now().Add(readFor))
	}
	return r.WithContext(context.WithValue(r.Context(), controllerKey{}, rc))
}

// peer is the client's address, a Funnel connection's original one, not the relay's, and how it came.
func peer(c net.Conn) (netip.Addr, string) {
	if t, ok := c.(*tls.Conn); ok {
		c = t.NetConn()
	}
	if f, ok := c.(*ipn.FunnelConn); ok {
		return f.Src.Addr().Unmap(), "internet"
	}
	a, _ := netip.ParseAddrPort(c.RemoteAddr().String())
	return a.Addr().Unmap(), "tailnet"
}

// key is an IPv4 address, or an IPv6 address's /48: a free tunnel broker hands one user a whole /48, so a /64 key
// would let one user be 65,536 sources.
func key(a netip.Addr) string {
	if a = a.Unmap(); a.Is4() {
		return a.String()
	}
	p, _ := a.Prefix(48)
	return p.String()
}

var tokenlessGets = map[string]bool{
	"/app/pair": true, "/app/": true, "/app/sw.js": true, "/app/offline.html": true, "/app/manifest.webmanifest": true, "/app/frame/kit.css": true,
}

// symbolLogo is the kernel's logo key (`app.rs` `logo_key`), matched decoded: the page escapes an index's `$`.
var symbolLogo = regexp.MustCompile(`^/app/logo/[a-z]+/[A-Z0-9.$^-]{1,24}$`)

var (
	pluginFile = regexp.MustCompile(`^/plugin/[^/]+/(frame|mark|ui/[^/]+)$`)
	frameKey   = regexp.MustCompile(`^[0-9a-f]{64}$`)
)

var tokenlessPosts = map[string]bool{
	"/verb/remote/challenge": true, "/verb/remote/pair/options": true, "/verb/remote/pair": true, "/app/token": true,
}

func handler(upstream *url.URL, offline []byte, now func() time.Time) http.Handler {
	proxy := &httputil.ReverseProxy{
		Rewrite: func(pr *httputil.ProxyRequest) {
			pr.SetURL(upstream)
			pr.Out.Host = pr.In.Host
			// The proxy drops what Connection names; the kernel judges the token this request was let through on.
			if v := pr.In.Header.Values("x-taji-token"); len(v) > 0 {
				pr.Out.Header["X-Taji-Token"] = v
			}
			pr.Out.Header.Del("x-taji-source")
			pr.Out.Header.Del("x-taji-via")
			if o, ok := pr.In.Context().Value(originKey{}).(origin); ok {
				pr.Out.Header.Set("x-taji-source", o.ip)
				pr.Out.Header.Set("x-taji-via", o.via)
			}
		},
		ModifyResponse: func(res *http.Response) error {
			// An upgraded socket lives as long as its peers keep it.
			if res.StatusCode != http.StatusSwitchingProtocols {
				res.Request.Context().Value(controllerKey{}).(*http.ResponseController).SetWriteDeadline(time.Now().Add(writeFor))
			}
			return nil
		},
		ErrorHandler: func(w http.ResponseWriter, r *http.Request, err error) {
			if _, ok := errors.AsType[*http.MaxBytesError](err); ok {
				w.WriteHeader(http.StatusRequestEntityTooLarge)
				return
			}
			w.Header().Set("Content-Type", "text/html; charset=utf-8")
			w.Header().Set("Cache-Control", "no-store")
			w.WriteHeader(http.StatusServiceUnavailable)
			w.Write(offline)
		},
	}
	posts := &limiter{now: now}
	// Tokened forwards, and a framed pane's keyed loads, keep a gauge of their own, so a tokenless flood cannot take an
	// unlocked phone's acts or panes; the kernel refuses a junk token on the head, so it holds no slot.
	tokenless, tokened := &gauge{by: map[string]int{}}, &gauge{by: map[string]int{}}
	forward := func(w http.ResponseWriter, r *http.Request, limit int64, open *gauge) {
		if r.ContentLength > limit {
			w.WriteHeader(http.StatusRequestEntityTooLarge)
			return
		}
		src := r.Context().Value(sourceKey{}).(string)
		if !open.enter(src) {
			w.WriteHeader(http.StatusTooManyRequests)
			return
		}
		defer open.leave(src)
		r.Body = http.MaxBytesReader(w, r.Body, limit)
		proxy.ServeHTTP(w, r)
	}
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		r = deadlines(w, r)
		p := r.URL.Path
		// A path the kernel's router could read differently (`..`, `//`, an escaped `/`) is never tokenless.
		plain := r.URL.RawPath == "" && (p == "/" || path.Clean(p) == strings.TrimSuffix(p, "/"))
		switch {
		case len(r.Header.Values("x-taji-token")) > 1:
			w.WriteHeader(http.StatusBadRequest)
		case r.Header.Get("x-taji-token") != "":
			forward(w, r, tokenedBody, tokened)
		case r.Method == http.MethodGet && symbolLogo.MatchString(p) && path.Clean(p) == p:
			forward(w, r, tokenlessBody, tokenless)
		case !plain:
			w.WriteHeader(http.StatusNotFound)
		case r.Method == http.MethodGet && p == "/":
			http.Redirect(w, r, "/app/", http.StatusFound)
		case r.Method == http.MethodGet && (tokenlessGet(p) || strings.HasPrefix(p, "/ws/") && isUpgrade(r)):
			forward(w, r, tokenlessBody, tokenless)
		case r.Method == http.MethodGet && pluginFile.MatchString(p) && hasFrameKey(r):
			forward(w, r, tokenlessBody, tokened)
		case r.Method == http.MethodPost && tokenlessPosts[p]:
			if !posts.allow(r.Context().Value(sourceKey{}).(string)) {
				w.WriteHeader(http.StatusTooManyRequests)
				return
			}
			forward(w, r, tokenlessBody, tokenless)
		default:
			w.WriteHeader(http.StatusNotFound)
		}
	})
}

func hasFrameKey(r *http.Request) bool {
	k := r.URL.Query()["key"]
	return len(k) == 1 && frameKey.MatchString(k[0])
}

func tokenlessGet(p string) bool {
	icon, _ := path.Match("/app/icon-*.png", p)
	return tokenlessGets[p] || icon || strings.HasPrefix(p, "/app/assets/") && len(p) > len("/app/assets/")
}

func isUpgrade(r *http.Request) bool {
	if !strings.EqualFold(r.Header.Get("Upgrade"), "websocket") {
		return false
	}
	for _, v := range r.Header.Values("Connection") {
		for t := range strings.SplitSeq(v, ",") {
			if strings.EqualFold(strings.TrimSpace(t), "upgrade") {
				return true
			}
		}
	}
	return false
}

// limiter counts each source's tokenless POSTs in fixed one-minute windows. There is no cap in all: twenty sources
// would fill one and shut out the user's phones; the gauge is what spares the kernel.
type limiter struct {
	mu     sync.Mutex
	now    func() time.Time
	window time.Time
	by     map[string]int
}

func (l *limiter) allow(src string) bool {
	l.mu.Lock()
	defer l.mu.Unlock()
	if t := l.now(); t.Sub(l.window) >= time.Minute {
		l.window, l.by = t, map[string]int{}
	}
	if l.by[src] >= postsPerSource {
		return false
	}
	l.by[src]++
	return true
}

// gauge counts the forwards open now, per source and in all.
type gauge struct {
	mu    sync.Mutex
	total int
	by    map[string]int
}

func (g *gauge) enter(src string) bool {
	g.mu.Lock()
	defer g.mu.Unlock()
	if g.by[src] >= openPerSource || g.total >= openInAll {
		return false
	}
	g.by[src]++
	g.total++
	return true
}

func (g *gauge) leave(src string) {
	g.mu.Lock()
	defer g.mu.Unlock()
	if g.by[src]--; g.by[src] == 0 {
		delete(g.by, src)
	}
	g.total--
}
