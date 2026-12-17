package main

import (
	"bufio"
	"bytes"
	"context"
	"crypto/tls"
	"crypto/x509"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"net/url"
	"os"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"tailscale.com/ipn"
	"tailscale.com/ipn/ipnstate"
	"tailscale.com/tailcfg"
)

var offlinePage = []byte("<p>Can't reach Taji</p>")

// kernel stands in for the kernel's second listener: it counts what reaches it, answers 200 with the path, and
// echoes a websocket upgrade's bytes.
func kernel(t *testing.T) (*httptest.Server, *atomic.Int32) {
	var hits atomic.Int32
	k := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits.Add(1)
		if r.Header.Get("Upgrade") == "websocket" {
			c, rw, _ := w.(http.Hijacker).Hijack()
			defer c.Close()
			rw.WriteString("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n")
			rw.Flush()
			line, _ := rw.ReadString('\n')
			rw.WriteString("echo " + line)
			rw.Flush()
			return
		}
		io.Copy(io.Discard, r.Body)
		w.Header().Set("X-Seen-Host", r.Host)
		w.Header().Set("X-Seen-Token", r.Header.Get("x-taji-token"))
		w.Header()["X-Seen-Source"] = r.Header.Values("x-taji-source")
		w.Header()["X-Seen-Via"] = r.Header.Values("x-taji-via")
		io.WriteString(w, r.URL.Path)
	}))
	t.Cleanup(k.Close)
	return k, &hits
}

// front is the sidecar's server over upstream, as Funnel's listener would carry it.
func front(t *testing.T, upstream string) *httptest.Server {
	u, _ := url.Parse(upstream)
	s := httptest.NewUnstartedServer(nil)
	s.Config = server(handler(u, offlinePage, time.Now))
	s.Start()
	t.Cleanup(s.Close)
	return s
}

func do(t *testing.T, req *http.Request) (*http.Response, string) {
	t.Helper()
	c := &http.Client{CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	res, err := c.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer res.Body.Close()
	body, _ := io.ReadAll(res.Body)
	return res, string(body)
}

func request(method, url string, body io.Reader) *http.Request {
	req, _ := http.NewRequest(method, url, body)
	return req
}

func TestAHeaderPast16KiBIs431(t *testing.T) {
	k, hits := kernel(t)
	f := front(t, k.URL)
	req := request("GET", f.URL+"/app/pair", nil)
	req.Header.Set("X-Big", strings.Repeat("a", 32<<10))
	if res, _ := do(t, req); res.StatusCode != http.StatusRequestHeaderFieldsTooLarge {
		t.Fatalf("got %d", res.StatusCode)
	}
	if hits.Load() != 0 {
		t.Fatal("forwarded")
	}
}

func TestBodyCaps(t *testing.T) {
	k, hits := kernel(t)
	f := front(t, k.URL)
	cases := []struct {
		name  string
		token string
		size  int
		// chunked hides the length, so the cap is met while forwarding.
		chunked bool
		want    int
	}{
		{"tokenless at the cap", "", tokenlessBody, false, 200},
		{"tokenless past the cap", "", tokenlessBody + 1, false, 413},
		{"tokenless chunked past the cap", "", tokenlessBody + 1, true, 413},
		{"tokened at the cap", "t", tokenedBody, false, 200},
		{"tokened past the cap", "t", tokenedBody + 1, false, 413},
		{"tokened chunked past the cap", "t", tokenedBody + 1, true, 413},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			var body io.Reader = bytes.NewReader(make([]byte, c.size))
			if c.chunked {
				body = io.MultiReader(body)
			}
			req := request("POST", f.URL+"/app/token", body)
			if c.token != "" {
				req.Header.Set("x-taji-token", c.token)
			}
			if res, _ := do(t, req); res.StatusCode != c.want {
				t.Fatalf("got %d, want %d", res.StatusCode, c.want)
			}
		})
	}
	if hits.Load() < 2 {
		t.Fatal("the bodies at the caps were not forwarded")
	}
}

// post is a tokenless POST from src; a 429 with a body is -1.
func post(h http.Handler, src string) int {
	req := httptest.NewRequestWithContext(context.WithValue(context.Background(), sourceKey{}, src), "POST", "/verb/remote/challenge", nil)
	w := httptest.NewRecorder()
	h.ServeHTTP(w, req)
	if w.Code == http.StatusTooManyRequests && w.Body.Len() != 0 {
		return -1
	}
	return w.Code
}

func TestTokenlessPostsAreCappedPerSourceAlone(t *testing.T) {
	k, _ := kernel(t)
	u, _ := url.Parse(k.URL)
	now := time.Unix(0, 0)
	h := handler(u, offlinePage, func() time.Time { return now })
	for s := 1; s <= 21; s++ {
		for i := range postsPerSource {
			if code := post(h, fmt.Sprintf("198.51.100.%d", s)); code != 200 {
				t.Fatalf("source %d post %d: %d", s, i, code)
			}
		}
		if code := post(h, fmt.Sprintf("198.51.100.%d", s)); code != 429 {
			t.Fatalf("source %d past its cap: %d", s, code)
		}
	}
	if code := post(h, "203.0.113.9"); code != 200 {
		t.Fatalf("a 22nd source: %d", code)
	}
	now = now.Add(time.Minute)
	if code := post(h, "198.51.100.1"); code != 200 {
		t.Fatalf("a minute later: %d", code)
	}
}

func TestOneIPv6Slash48IsOneSource(t *testing.T) {
	k, _ := kernel(t)
	u, _ := url.Parse(k.URL)
	h := handler(u, offlinePage, time.Now)
	for range postsPerSource {
		post(h, key(netip.MustParseAddr("2001:db8:1:2::1")))
	}
	if code := post(h, key(netip.MustParseAddr("2001:db8:1:ffff::9"))); code != 429 {
		t.Fatalf("the same /48: %d", code)
	}
	if code := post(h, key(netip.MustParseAddr("2001:db8:2::1"))); code != 200 {
		t.Fatalf("the next /48: %d", code)
	}
	if key(netip.MustParseAddr("::ffff:198.51.100.1")) != "198.51.100.1" {
		t.Fatal("a mapped IPv4 address is not its IPv4 key")
	}
}

// get is a tokenless GET from src, given up after 5 s so that one let through to the held kernel fails the test.
func get(h http.Handler, src string) int {
	ctx, cancel := context.WithTimeout(context.WithValue(context.Background(), sourceKey{}, src), 5*time.Second)
	defer cancel()
	req := httptest.NewRequestWithContext(ctx, "GET", "/app/pair", nil)
	w := httptest.NewRecorder()
	h.ServeHTTP(w, req)
	return w.Code
}

func TestOpenForwardsAreCappedPerSourceAndInAll(t *testing.T) {
	var arrived atomic.Int32
	release := make(chan struct{})
	k := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		arrived.Add(1)
		select {
		case <-release:
		case <-r.Context().Done():
		}
	}))
	t.Cleanup(k.Close)
	u, _ := url.Parse(k.URL)
	h := handler(u, offlinePage, time.Now)
	var held sync.WaitGroup
	hold := func(src string, n int) {
		for range n {
			held.Go(func() { get(h, src) })
		}
	}
	waitFor := func(n int32) {
		for deadline := time.Now().Add(5 * time.Second); arrived.Load() < n; time.Sleep(time.Millisecond) {
			if time.Now().After(deadline) {
				t.Fatalf("%d of %d reached the kernel", arrived.Load(), n)
			}
		}
	}
	hold("198.51.100.1", openPerSource)
	waitFor(openPerSource)
	if code := get(h, "198.51.100.1"); code != 429 {
		t.Fatalf("the source's 17th: %d", code)
	}
	// A source at a time: 256 dials at once overflow macOS's listen backlog of 128, and a dropped SYN waits seconds.
	for s := 2; s <= openInAll/openPerSource; s++ {
		hold(fmt.Sprintf("198.51.100.%d", s), openPerSource)
		waitFor(int32(s * openPerSource))
	}
	if code := get(h, "203.0.113.9"); code != 429 {
		t.Fatalf("the 257th: %d", code)
	}
	// A phone's own acts keep a pool of their own: the kernel refuses a junk token on the head, so it holds no slot.
	held.Go(func() {
		ctx, cancel := context.WithTimeout(context.WithValue(context.Background(), sourceKey{}, "203.0.113.9"), 5*time.Second)
		defer cancel()
		req := httptest.NewRequestWithContext(ctx, "GET", "/read/desks", nil)
		req.Header.Set("x-taji-token", "t")
		h.ServeHTTP(httptest.NewRecorder(), req)
	})
	// So does a framed pane's keyed load, which the kernel judges as it judges a token.
	held.Go(func() {
		ctx, cancel := context.WithTimeout(context.WithValue(context.Background(), sourceKey{}, "203.0.113.9"), 5*time.Second)
		defer cancel()
		req := httptest.NewRequestWithContext(ctx, "GET", "/plugin/p/frame?key="+strings.Repeat("a0", 32), nil)
		h.ServeHTTP(httptest.NewRecorder(), req)
	})
	waitFor(openInAll + 2)
	close(release)
	held.Wait()
	if code := get(h, "198.51.100.1"); code != 200 {
		t.Fatalf("once they ended: %d", code)
	}
}

func TestASlowBodyIsCutAtTheReadDeadline(t *testing.T) {
	readFor = 300 * time.Millisecond
	t.Cleanup(func() { readFor = 30 * time.Second })
	ended := make(chan struct{})
	k := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		defer close(ended)
		io.Copy(io.Discard, r.Body)
	}))
	t.Cleanup(k.Close)
	f := front(t, k.URL)
	c, err := net.Dial("tcp", f.Listener.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	io.WriteString(c, "GET /app/pair HTTP/1.1\r\nHost: taji.example.ts.net\r\nContent-Length: 65536\r\n\r\na")
	select {
	case <-ended:
	case <-time.After(5 * time.Second):
		t.Fatal("the kernel's handler still waits on the body")
	}
}

func shorten(t *testing.T) {
	readFor, writeFor = 300*time.Millisecond, 300*time.Millisecond
	t.Cleanup(func() { readFor, writeFor = 30*time.Second, 120*time.Second })
}

func TestALongWaitForTheKernelIsNotCut(t *testing.T) {
	shorten(t)
	k := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		time.Sleep(time.Second)
		w.Write(body)
	}))
	t.Cleanup(k.Close)
	f := front(t, k.URL)
	for _, req := range []*http.Request{
		request("GET", f.URL+"/read/desks", nil),
		request("POST", f.URL+"/verb/channels/link", strings.NewReader(`{"form":"discord"}`)),
		request("POST", f.URL+"/verb/channels/link", io.MultiReader(strings.NewReader(`{"form":"discord"}`))),
	} {
		req.Header.Set("x-taji-token", "abc")
		if res, body := do(t, req); res.StatusCode != 200 || req.Method == "POST" && !strings.HasPrefix(body, `{"form"`) {
			t.Fatalf("%s %s: %d %q", req.Method, req.URL.Path, res.StatusCode, body)
		}
	}
}

func TestASlowReaderIsCutAtTheWriteDeadlineFromTheAnswersStart(t *testing.T) {
	shorten(t)
	ended := make(chan struct{})
	k := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		defer close(ended)
		time.Sleep(time.Second)
		chunk := make([]byte, 64<<10)
		for {
			if _, err := w.Write(chunk); err != nil {
				return
			}
		}
	}))
	t.Cleanup(k.Close)
	f := front(t, k.URL)
	c, err := net.Dial("tcp", f.Listener.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	io.WriteString(c, "GET /read/desks HTTP/1.1\r\nHost: taji.example.ts.net\r\nx-taji-token: abc\r\n\r\n")
	// The status line after the kernel's second-long wait: the deadline starts with the answer, not the request.
	if line, err := bufio.NewReader(c).ReadString('\n'); line != "HTTP/1.1 200 OK\r\n" {
		t.Fatalf("%q %v", line, err)
	}
	select {
	case <-ended:
	case <-time.After(5 * time.Second):
		t.Fatal("the kernel still writes to a client that stopped reading")
	}
}

func TestMoreThanOneTokenIsAnEmpty400(t *testing.T) {
	k, hits := kernel(t)
	f := front(t, k.URL)
	req := request("GET", f.URL+"/read/desks", nil)
	req.Header.Add("x-taji-token", "a")
	req.Header.Add("x-taji-token", "b")
	if res, body := do(t, req); res.StatusCode != 400 || body != "" {
		t.Fatalf("%d %q", res.StatusCode, body)
	}
	if hits.Load() != 0 {
		t.Fatal("forwarded")
	}
}

func TestAnUnlistedPathIsAnEmpty404(t *testing.T) {
	k, hits := kernel(t)
	f := front(t, k.URL)
	for _, p := range []string{"/.env", "/.git/HEAD", "/read/desks", "/app/assets/../../read/desks", "/app/assets/", "/app/pair/x", "/ws/live"} {
		res, body := do(t, request("GET", f.URL+p, nil))
		if res.StatusCode != 404 || body != "" {
			t.Fatalf("%s: %d %q", p, res.StatusCode, body)
		}
	}
	if res, body := do(t, request("POST", f.URL+"/app/pair", nil)); res.StatusCode != 404 || body != "" {
		t.Fatalf("POST /app/pair: %d %q", res.StatusCode, body)
	}
	if hits.Load() != 0 {
		t.Fatalf("%d forwarded", hits.Load())
	}
}

func TestTheListedPathsAreForwarded(t *testing.T) {
	k, _ := kernel(t)
	f := front(t, k.URL)
	for _, p := range []string{"/app/pair", "/app/", "/app/assets/index-1a2b.js", "/app/sw.js", "/app/offline.html", "/app/manifest.webmanifest", "/app/frame/kit.css", "/app/icon-192.png"} {
		if res, body := do(t, request("GET", f.URL+p, nil)); res.StatusCode != 200 || body != p {
			t.Fatalf("%s: %d %q", p, res.StatusCode, body)
		}
	}
}

func TestAFramedPluginsFilesAreForwardedOnlyUnderAKey(t *testing.T) {
	k, hits := kernel(t)
	f := front(t, k.URL)
	good := strings.Repeat("a0", 32)
	for _, tc := range []struct{ raw, path string }{
		{"/plugin/p/frame?key=" + good, "/plugin/p/frame"},
		{"/plugin/p/frame?key=" + good + "&gl=1", "/plugin/p/frame"},
		{"/plugin/p/mark?key=" + good, "/plugin/p/mark"},
		{"/plugin/p/ui/index.js?key=" + good, "/plugin/p/ui/index.js"},
		{"/plugin/p/ui/index.css?key=" + good, "/plugin/p/ui/index.css"},
	} {
		if res, body := do(t, request("GET", f.URL+tc.raw, nil)); res.StatusCode != 200 || body != tc.path {
			t.Fatalf("%s: %d %q", tc.raw, res.StatusCode, body)
		}
	}
	before := hits.Load()
	for _, raw := range []string{
		"/plugin/p/frame",
		"/plugin/p/mark",
		"/plugin/p/ui/index.js",
		"/plugin/p/frame?key=" + good + "&key=" + good,
		"/plugin/p/frame?key=" + good[:63],
		"/plugin/p/frame?key=" + good + "a",
		"/plugin/p/frame?key=" + strings.Repeat("A", 64),
		"/plugin/p/ui/a/b?key=" + good,
		"/plugin/p/frame/x?key=" + good,
		"/plugin/p/other?key=" + good,
		"/plugin/p/ui/?key=" + good,
		"/plugin/p/ui/..?key=" + good,
		"/plugin/p/ui/a%2Fb?key=" + good,
	} {
		if res, body := do(t, request("GET", f.URL+raw, nil)); res.StatusCode != 404 || body != "" {
			t.Fatalf("%s: %d %q", raw, res.StatusCode, body)
		}
	}
	if res, body := do(t, request("POST", f.URL+"/plugin/p/frame?key="+good, nil)); res.StatusCode != 404 || body != "" {
		t.Fatalf("POST: %d %q", res.StatusCode, body)
	}
	if hits.Load() != before {
		t.Fatalf("%d forwarded", hits.Load()-before)
	}
}

func TestASymbolsLogoIsForwardedWithoutAToken(t *testing.T) {
	k, hits := kernel(t)
	f := front(t, k.URL)
	// The page escapes the symbol, so an index's `$` comes as %24.
	for p, seen := range map[string]string{"/app/logo/stocks/AAPL": "/app/logo/stocks/AAPL", "/app/logo/indices/%24SPX": "/app/logo/indices/$SPX", "/app/logo/stocks/BRK.B": "/app/logo/stocks/BRK.B"} {
		if res, body := do(t, request("GET", f.URL+p, nil)); res.StatusCode != 200 || body != seen {
			t.Fatalf("%s: %d %q", p, res.StatusCode, body)
		}
	}
	before := hits.Load()
	for _, p := range []string{"/app/logo/stocks/..", "/app/logo/stocks/.", "/app/logo/stocks/A%2FB", "/app/logo/stocks/A/B", "/app/logo/Stocks/AAPL", "/app/logo/stocks/aapl", "/app/logo/stocks/", "/app/logo/stocks/ABCDEFGHIJKLMNOPQRSTUVWXY", "/app/logo/x/%2e%2e/%2e%2e/read/desks"} {
		if res, body := do(t, request("GET", f.URL+p, nil)); res.StatusCode != 404 || body != "" {
			t.Fatalf("%s: %d %q", p, res.StatusCode, body)
		}
	}
	if res, _ := do(t, request("POST", f.URL+"/app/logo/stocks/AAPL", nil)); res.StatusCode != 404 {
		t.Fatalf("POST: %d", res.StatusCode)
	}
	if hits.Load() != before {
		t.Fatalf("%d forwarded", hits.Load()-before)
	}
}

// A paired phone on the host's bare address opens on Unlock, not Pair.
func TestTheRootRedirectsToUnlock(t *testing.T) {
	k, hits := kernel(t)
	f := front(t, k.URL)
	res, _ := do(t, request("GET", f.URL+"/", nil))
	if res.StatusCode != 302 || res.Header.Get("Location") != "/app/" {
		t.Fatalf("%d %q", res.StatusCode, res.Header.Get("Location"))
	}
	if hits.Load() != 0 {
		t.Fatal("forwarded")
	}
}

func TestATokenedRequestIsForwardedWithItsHostAndToken(t *testing.T) {
	k, _ := kernel(t)
	f := front(t, k.URL)
	req := request("GET", f.URL+"/read/desks", nil)
	req.Host = "taji.example.ts.net"
	req.Header.Set("x-taji-token", "abc")
	res, body := do(t, req)
	if res.StatusCode != 200 || body != "/read/desks" {
		t.Fatalf("%d %q", res.StatusCode, body)
	}
	if res.Header.Get("X-Seen-Host") != "taji.example.ts.net" || res.Header.Get("X-Seen-Token") != "abc" {
		t.Fatalf("host %q token %q", res.Header.Get("X-Seen-Host"), res.Header.Get("X-Seen-Token"))
	}
}

// A token judged here reaches the kernel though Connection names it, else the request skips the tokenless caps.
func TestATokenNamedInConnectionStillReachesTheKernel(t *testing.T) {
	k, _ := kernel(t)
	f := front(t, k.URL)
	req := request("POST", f.URL+"/verb/remote/challenge", nil)
	req.Header.Set("x-taji-token", "abc")
	req.Header.Set("Connection", "x-taji-token")
	res, _ := do(t, req)
	if got := res.Header.Get("X-Seen-Token"); got != "abc" {
		t.Fatalf("the kernel heard token %q", got)
	}
}

// A client's own x-taji-source and x-taji-via never reach the kernel; it hears the connection as the sidecar saw it.
func TestTheKernelHearsTheConnectionNotTheClientsHeaders(t *testing.T) {
	k, _ := kernel(t)
	u, _ := url.Parse(k.URL)
	h := handler(u, offlinePage, time.Now)
	srv := server(h)
	funnel := &ipn.FunnelConn{Conn: pipeEnd{"100.64.0.1:443"}, Src: netip.MustParseAddrPort("[2001:db8:1:2::9]:5000")}
	for _, tc := range []struct {
		name, ip, via string
		conn          net.Conn
	}{
		{"funnel", "2001:db8:1:2::9", "internet", funnel},
		{"funnel in tls", "2001:db8:1:2::9", "internet", tls.Server(funnel, &tls.Config{})},
		{"tailnet", "100.101.102.103", "tailnet", pipeEnd{"100.101.102.103:41641"}},
		{"mapped tailnet", "100.101.102.103", "tailnet", pipeEnd{"[::ffff:100.101.102.103]:41641"}},
	} {
		ctx := srv.ConnContext(context.Background(), tc.conn)
		req := httptest.NewRequestWithContext(ctx, "GET", "/app/pair", nil)
		req.Header.Set("x-taji-source", "203.0.113.7")
		req.Header.Add("x-taji-source", "203.0.113.8")
		req.Header.Set("X-Taji-Via", "tailnet")
		req.Header.Set("Connection", "x-taji-via")
		w := httptest.NewRecorder()
		h.ServeHTTP(w, req)
		if w.Code != 200 {
			t.Fatalf("%s: %d", tc.name, w.Code)
		}
		if got := w.Header()["X-Seen-Source"]; len(got) != 1 || got[0] != tc.ip {
			t.Fatalf("%s: the kernel heard source %q", tc.name, got)
		}
		if got := w.Header()["X-Seen-Via"]; len(got) != 1 || got[0] != tc.via {
			t.Fatalf("%s: the kernel heard via %q", tc.name, got)
		}
	}
}

// pipeEnd is a connection that is only its remote address.
type pipeEnd struct{ remote string }

func (p pipeEnd) RemoteAddr() net.Addr           { return addr(p.remote) }
func (pipeEnd) Read([]byte) (int, error)         { return 0, io.EOF }
func (pipeEnd) Write(b []byte) (int, error)      { return len(b), nil }
func (pipeEnd) Close() error                     { return nil }
func (pipeEnd) LocalAddr() net.Addr              { return addr("") }
func (pipeEnd) SetDeadline(time.Time) error      { return nil }
func (pipeEnd) SetReadDeadline(time.Time) error  { return nil }
func (pipeEnd) SetWriteDeadline(time.Time) error { return nil }

type addr string

func (a addr) Network() string { return "tcp" }
func (a addr) String() string  { return string(a) }

func TestAWebsocketUpgradeIsForwardedOverHTTP11OnTheH2Listener(t *testing.T) {
	k, _ := kernel(t)
	f := frontTLS(t, k.URL)
	c, err := tls.DialWithDialer(&net.Dialer{Timeout: 5 * time.Second}, "tcp", f.Listener.Addr().String(),
		&tls.Config{RootCAs: poolOf(f), NextProtos: []string{"http/1.1"}})
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	if p := c.ConnectionState().NegotiatedProtocol; p != "http/1.1" {
		t.Fatalf("negotiated %q", p)
	}
	io.WriteString(c, "GET /ws/live HTTP/1.1\r\nHost: taji.example.ts.net\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n")
	r := bufio.NewReader(c)
	res, err := http.ReadResponse(r, nil)
	if err != nil || res.StatusCode != http.StatusSwitchingProtocols {
		t.Fatalf("%v %v", res, err)
	}
	io.WriteString(c, "auth\n")
	if line, _ := r.ReadString('\n'); line != "echo auth\n" {
		t.Fatalf("%q", line)
	}
}

// frontTLS is front on a TLS listener that offers funnelProtos, as Funnel's does.
func frontTLS(t *testing.T, upstream string) *httptest.Server {
	u, _ := url.Parse(upstream)
	s := httptest.NewUnstartedServer(nil)
	s.Config = server(handler(u, offlinePage, time.Now))
	s.TLS = &tls.Config{NextProtos: funnelProtos}
	s.StartTLS()
	t.Cleanup(s.Close)
	return s
}

func poolOf(f *httptest.Server) *x509.CertPool {
	pool := x509.NewCertPool()
	pool.AddCert(f.Certificate())
	return pool
}

// tlsClient dials f offering protos, counting its dials.
func tlsClient(f *httptest.Server, wrap func(net.Conn) net.Conn, protos ...string) (*http.Client, *atomic.Int32) {
	var dials atomic.Int32
	var offered http.Protocols
	for _, p := range protos {
		offered.SetHTTP1(p == "http/1.1" || offered.HTTP1())
		offered.SetHTTP2(p == "h2" || offered.HTTP2())
	}
	tr := &http.Transport{
		TLSClientConfig: &tls.Config{RootCAs: poolOf(f)},
		Protocols:       &offered,
		DialContext: func(ctx context.Context, network, addr string) (net.Conn, error) {
			dials.Add(1)
			c, err := (&net.Dialer{}).DialContext(ctx, network, addr)
			if err == nil && wrap != nil {
				c = wrap(c)
			}
			return c, err
		},
	}
	return &http.Client{Transport: tr, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}, &dials
}

func TestAClientOfferingH2NegotiatesItAndIsForwarded(t *testing.T) {
	k, _ := kernel(t)
	f := frontTLS(t, k.URL)
	c, _ := tlsClient(f, nil, "h2", "http/1.1")
	req := request("GET", f.URL+"/app/pair", nil)
	res, err := c.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer res.Body.Close()
	body, _ := io.ReadAll(res.Body)
	if res.ProtoMajor != 2 || res.StatusCode != 200 || string(body) != "/app/pair" {
		t.Fatalf("%s %d %q", res.Proto, res.StatusCode, body)
	}
	// The connection's address reaches the kernel under h2 as under HTTP/1.1.
	if res.Header.Get("X-Seen-Source") != "127.0.0.1" || res.Header.Get("X-Seen-Via") != "tailnet" {
		t.Fatalf("%v", res.Header)
	}
}

func TestAClientOfferingOnlyHTTP11IsForwarded(t *testing.T) {
	k, _ := kernel(t)
	f := frontTLS(t, k.URL)
	c, _ := tlsClient(f, nil, "http/1.1")
	res, err := c.Do(request("GET", f.URL+"/app/pair", nil))
	if err != nil {
		t.Fatal(err)
	}
	defer res.Body.Close()
	body, _ := io.ReadAll(res.Body)
	if res.ProtoMajor != 1 || res.StatusCode != 200 || string(body) != "/app/pair" {
		t.Fatalf("%s %d %q", res.Proto, res.StatusCode, body)
	}
}

func TestOpenForwardsAreCappedPerSourceAcrossOneH2Connection(t *testing.T) {
	var arrived atomic.Int32
	release := make(chan struct{})
	k := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/app/pair" {
			return
		}
		arrived.Add(1)
		select {
		case <-release:
		case <-r.Context().Done():
		}
	}))
	t.Cleanup(k.Close)
	f := frontTLS(t, k.URL)
	c, dials := tlsClient(f, nil, "h2", "http/1.1")
	// Concurrent first requests would each dial before one connection is known to speak h2.
	warm, err := c.Get(f.URL + "/app/pair")
	if err != nil {
		t.Fatal(err)
	}
	warm.Body.Close()
	var held sync.WaitGroup
	t.Cleanup(func() { close(release); held.Wait() })
	for range openPerSource {
		held.Go(func() {
			req := request("GET", f.URL+"/read/desks", nil)
			req.Header.Set("x-taji-token", "abc")
			if res, err := c.Do(req); err == nil {
				res.Body.Close()
			}
		})
	}
	for deadline := time.Now().Add(5 * time.Second); arrived.Load() < openPerSource; time.Sleep(time.Millisecond) {
		if time.Now().After(deadline) {
			t.Fatalf("%d of %d reached the kernel", arrived.Load(), openPerSource)
		}
	}
	req := request("GET", f.URL+"/read/desks", nil)
	req.Header.Set("x-taji-token", "abc")
	res, err := c.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	res.Body.Close()
	if res.ProtoMajor != 2 || res.StatusCode != http.StatusTooManyRequests || dials.Load() != 1 {
		t.Fatalf("the 17th: %s %d over %d connections", res.Proto, res.StatusCode, dials.Load())
	}
}

// gated is a connection whose reads block once stall is set, as a client that stops reading its socket.
type gated struct {
	net.Conn
	stall   *atomic.Bool
	release chan struct{}
}

func (g gated) Read(b []byte) (int, error) {
	if g.stall.Load() {
		<-g.release
	}
	return g.Conn.Read(b)
}

func TestAStalledH2ResponseIsCutAtTheWriteDeadlineAndTheConnectionsOtherStreamsLive(t *testing.T) {
	shorten(t)
	ended := make(chan struct{})
	k := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/read/stalled" {
			io.WriteString(w, "ok")
			return
		}
		defer close(ended)
		chunk := make([]byte, 64<<10)
		for {
			if _, err := w.Write(chunk); err != nil {
				return
			}
		}
	}))
	t.Cleanup(k.Close)
	f := frontTLS(t, k.URL)
	c, dials := tlsClient(f, nil, "h2", "http/1.1")
	req := request("GET", f.URL+"/read/stalled", nil)
	req.Header.Set("x-taji-token", "abc")
	// Never read: the stream's window fills and the kernel's write blocks.
	res, err := c.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer res.Body.Close()
	select {
	case <-ended:
	case <-time.After(5 * time.Second):
		t.Fatal("the kernel still writes to a stream that stopped reading")
	}
	other := request("GET", f.URL+"/app/pair", nil)
	if res, body := doWith(t, c, other); res.ProtoMajor != 2 || body != "ok" || dials.Load() != 1 {
		t.Fatalf("%s %q over %d connections", res.Proto, body, dials.Load())
	}
}

func TestAnH2ClientThatStopsReadingItsSocketIsCutAtTheWriteDeadline(t *testing.T) {
	shorten(t)
	ended := make(chan struct{})
	k := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		defer close(ended)
		chunk := make([]byte, 64<<10)
		for {
			if _, err := w.Write(chunk); err != nil {
				return
			}
		}
	}))
	t.Cleanup(k.Close)
	f := frontTLS(t, k.URL)
	var stall atomic.Bool
	release := make(chan struct{})
	t.Cleanup(func() { close(release) })
	c, _ := tlsClient(f, func(n net.Conn) net.Conn {
		n.(*net.TCPConn).SetReadBuffer(16 << 10)
		return gated{n, &stall, release}
	}, "h2")
	c.Transport.(*http.Transport).HTTP2 = &http.HTTP2Config{MaxReceiveBufferPerStream: 1 << 30, MaxReceiveBufferPerConnection: 1 << 30}
	req := request("GET", f.URL+"/read/desks", nil)
	req.Header.Set("x-taji-token", "abc")
	res, err := c.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer res.Body.Close()
	stall.Store(true)
	select {
	case <-ended:
	// The h2 server frees the stream only once the cut connection's Close returns, and crypto/tls's Close waits up to
	// 5 s (conn.go closeNotify) for its close_notify, which a full socket buffer takes only when a little room is left.
	case <-time.After(writeFor + 5*time.Second + 2*time.Second):
		t.Fatal("the connection's writer is still blocked on a client that stopped reading")
	}
}

func doWith(t *testing.T, c *http.Client, req *http.Request) (*http.Response, string) {
	t.Helper()
	res, err := c.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer res.Body.Close()
	body, _ := io.ReadAll(res.Body)
	return res, string(body)
}

func TestTokenlessPostsAreCappedPerSourceUnderH2(t *testing.T) {
	k, hits := kernel(t)
	f := frontTLS(t, k.URL)
	c, _ := tlsClient(f, nil, "h2", "http/1.1")
	for i := range postsPerSource + 1 {
		res, _ := doWith(t, c, request("POST", f.URL+"/verb/remote/challenge", strings.NewReader("{}")))
		want := http.StatusOK
		if i == postsPerSource {
			want = http.StatusTooManyRequests
		}
		if res.ProtoMajor != 2 || res.StatusCode != want {
			t.Fatalf("POST %d: %s %d", i+1, res.Proto, res.StatusCode)
		}
	}
	if hits.Load() != postsPerSource {
		t.Fatalf("%d reached the kernel", hits.Load())
	}
}

func TestBodyCapsAndTheReadDeadlineHoldPerH2Stream(t *testing.T) {
	shorten(t)
	ended := make(chan struct{})
	k := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/app/token" {
			defer close(ended)
		}
		io.Copy(io.Discard, r.Body)
	}))
	t.Cleanup(k.Close)
	f := frontTLS(t, k.URL)
	c, _ := tlsClient(f, nil, "h2", "http/1.1")
	if res, _ := doWith(t, c, request("POST", f.URL+"/verb/remote/pair", strings.NewReader(strings.Repeat("a", tokenlessBody+1)))); res.ProtoMajor != 2 || res.StatusCode != http.StatusRequestEntityTooLarge {
		t.Fatalf("%s %d", res.Proto, res.StatusCode)
	}
	pr, pw := io.Pipe()
	t.Cleanup(func() { pw.Close() })
	go pw.Write([]byte("a"))
	go c.Do(request("POST", f.URL+"/app/token", pr))
	select {
	case <-ended:
	case <-time.After(5 * time.Second):
		t.Fatal("the kernel's handler still waits on the body")
	}
}

func TestAnH2ConnectionHoldingNoStreamIsClosedAtTheIdleTimeout(t *testing.T) {
	k, _ := kernel(t)
	u, _ := url.Parse(k.URL)
	s := httptest.NewUnstartedServer(nil)
	s.Config = server(handler(u, offlinePage, time.Now))
	s.Config.IdleTimeout = time.Second
	s.TLS = &tls.Config{NextProtos: funnelProtos}
	s.StartTLS()
	t.Cleanup(s.Close)
	c, err := tls.Dial("tcp", s.Listener.Addr().String(), &tls.Config{RootCAs: poolOf(s), NextProtos: []string{"h2"}})
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	// The preface, empty SETTINGS, then HEADERS on stream 1 without END_HEADERS: a header block never finished.
	io.WriteString(c, "PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\x00\x00\x00\x04\x00\x00\x00\x00\x00\x00\x00\x01\x01\x00\x00\x00\x00\x01\x82")
	c.SetReadDeadline(time.Now().Add(300 * time.Millisecond))
	if _, err := io.Copy(io.Discard, c); !errors.Is(err, os.ErrDeadlineExceeded) {
		t.Fatalf("closed before the idle timeout: %v", err)
	}
	c.SetReadDeadline(time.Now().Add(5 * time.Second))
	if _, err := io.Copy(io.Discard, c); errors.Is(err, os.ErrDeadlineExceeded) {
		t.Fatal("the connection is still open")
	}
}

func TestTheKernelDownIsTheOfflinePage(t *testing.T) {
	ln, _ := net.Listen("tcp", "127.0.0.1:0")
	down := "http://" + ln.Addr().String()
	ln.Close()
	f := front(t, down)
	for _, req := range []*http.Request{request("GET", f.URL+"/app/pair", nil), func() *http.Request {
		r := request("GET", f.URL+"/read/desks", nil)
		r.Header.Set("x-taji-token", "abc")
		return r
	}()} {
		res, body := do(t, req)
		if res.StatusCode != 503 || res.Header.Get("Cache-Control") != "no-store" || body != string(offlinePage) {
			t.Fatalf("%s: %d %q %q", req.URL.Path, res.StatusCode, res.Header.Get("Cache-Control"), body)
		}
	}
}

func TestEventLines(t *testing.T) {
	expiry := time.Unix(1795000000, 0)
	self := &ipnstate.PeerStatus{UserID: 7, KeyExpiry: &expiry}
	running := &ipnstate.Status{BackendState: "Running", Self: self, User: map[tailcfg.UserID]tailcfg.UserProfile{7: {LoginName: "a@example.com"}}}
	cases := []struct {
		ev   event
		want string
	}{
		{signIn(&ipnstate.Status{BackendState: "NeedsLogin", AuthURL: "https://login.tailscale.com/a/x"}, false), `{"auth":"https://login.tailscale.com/a/x"}`},
		{signIn(&ipnstate.Status{BackendState: "NeedsLogin"}, true), `{"failed":{"word":"signed_out","say":"logged out"}}`},
		{signIn(&ipnstate.Status{BackendState: "Starting", Self: &ipnstate.PeerStatus{Expired: true}}, true), `{"failed":{"word":"signed_out","say":"the machine's key expired"}}`},
		{consent(&tailcfg.QueryFeatureResponse{URL: "https://login.tailscale.com/f/funnel?node=x"}), `{"consent":"https://login.tailscale.com/f/funnel?node=x"}`},
		{consent(&tailcfg.QueryFeatureResponse{Text: "Ask your admin."}), `{"failed":{"word":"not_allowed","say":"Ask your admin."}}`},
		// Nothing to press: the grant is on its way, so the sheet shows the wait, not a press with no page.
		{consent(&tailcfg.QueryFeatureResponse{Complete: true}), `{"resolving":""}`},
		{event{"resolving": "taji.example.ts.net"}, `{"resolving":"taji.example.ts.net"}`},
		{up(running, "taji.example.ts.net"), `{"up":{"host":"taji.example.ts.net","login":"a@example.com","expires_utc":1795000000}}`},
		{up(&ipnstate.Status{Self: &ipnstate.PeerStatus{}, User: running.User}, "taji.example.ts.net"), `{"up":{"host":"taji.example.ts.net","login":"","expires_utc":null}}`},
	}
	for _, c := range cases {
		var b bytes.Buffer
		e := &emitter{w: &b}
		e.send(c.ev)
		e.send(c.ev)
		if b.String() != c.want+"\n" {
			t.Fatalf("got %q, want %q once", b.String(), c.want)
		}
	}
	if got := signIn(&ipnstate.Status{BackendState: "NeedsMachineAuth"}, true); got["failed"] != (failure{"unapproved", "the tailnet's admin must approve the machine taji"}) {
		t.Fatalf("machine auth: %v", got)
	}
	if signIn(&ipnstate.Status{BackendState: "Starting"}, false) != nil {
		t.Fatal("a wait sent an event")
	}
}

func TestResolvingIsUnansweredTenMinutesAfterItsFirstOnce(t *testing.T) {
	at := time.Unix(1795000000, 0)
	a := &arm{now: func() time.Time { return at }}
	wait := event{"resolving": "taji.example.ts.net"}
	if got := a.bound(event{"resolving": ""}); got["resolving"] != "" {
		t.Fatalf("first: %v", got)
	}
	at = at.Add(resolveFor - time.Second)
	if got := a.bound(wait); got["resolving"] != "taji.example.ts.net" {
		t.Fatalf("within the bound: %v", got)
	}
	at = at.Add(time.Second)
	if got := a.bound(wait); got["failed"] != (failure{"unanswered", "taji.example.ts.net did not answer from the internet"}) {
		t.Fatalf("at the bound: %v", got)
	}
	if got := a.bound(wait); got != nil {
		t.Fatalf("twice: %v", got)
	}
	if got := a.bound(event{"auth": "https://login.tailscale.com/a/x"}); got["auth"] == nil {
		t.Fatalf("not a wait: %v", got)
	}
}

func TestPastTheBoundTheNameIsProbedOnceAMinute(t *testing.T) {
	var hits atomic.Int32
	doh := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits.Add(1)
		w.Header().Set("Content-Type", "application/dns-json")
		io.WriteString(w, `{"Status":3}`)
	}))
	t.Cleanup(doh.Close)
	pool := x509.NewCertPool()
	pool.AddCert(doh.Certificate())
	oldURL, oldTLS := dohURL, probeTLS
	t.Cleanup(func() { dohURL, probeTLS = oldURL, oldTLS })
	dohURL, probeTLS = doh.URL+"/dns-query", &tls.Config{RootCAs: pool}

	at := time.Unix(1795000000, 0)
	a := &arm{now: func() time.Time { return at }}
	probes := func(want int32) {
		t.Helper()
		if got := hits.Load() / 2; got != want {
			t.Fatalf("at +%s: %d probes, want %d", at.Sub(time.Unix(1795000000, 0)), got, want)
		}
	}
	for range 2 {
		a.probe(context.Background(), "taji.example.ts.net")
		at = at.Add(time.Second)
	}
	probes(2)
	// The last probe was at +1s.
	a.unanswered = true
	at = time.Unix(1795000000, 0).Add(time.Second + time.Minute - time.Millisecond)
	a.probe(context.Background(), "taji.example.ts.net")
	probes(2)
	at = at.Add(time.Millisecond)
	a.probe(context.Background(), "taji.example.ts.net")
	probes(3)
	at = at.Add(time.Second)
	a.probe(context.Background(), "taji.example.ts.net")
	probes(3)
}

func TestANameThatStopsAnsweringIsLostAfterThreeMissedMinutes(t *testing.T) {
	var hits atomic.Int32
	doh := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits.Add(1)
		w.Header().Set("Content-Type", "application/dns-json")
		io.WriteString(w, `{"Status":3}`)
	}))
	t.Cleanup(doh.Close)
	pool := x509.NewCertPool()
	pool.AddCert(doh.Certificate())
	oldURL, oldTLS := dohURL, probeTLS
	t.Cleanup(func() { dohURL, probeTLS = oldURL, oldTLS })
	dohURL, probeTLS = doh.URL+"/dns-query", &tls.Config{RootCAs: pool}

	start := time.Unix(1795000000, 0)
	at := start
	// Answered at start: the name was public.
	a := &arm{now: func() time.Time { return at }, public: true, probed: start}
	for i, want := range []event{nil, nil, failed("lost", "taji.example.ts.net stopped answering from the internet")} {
		at = start.Add(time.Duration(i)*time.Minute + time.Minute - time.Millisecond)
		if ev := a.watch(context.Background(), "taji.example.ts.net"); ev != nil {
			t.Fatalf("at +%s, between probes: %v", at.Sub(start), ev)
		}
		at = at.Add(time.Millisecond)
		if ev := a.watch(context.Background(), "taji.example.ts.net"); fmt.Sprint(ev) != fmt.Sprint(want) {
			t.Fatalf("at +%s: %v, want %v", at.Sub(start), ev, want)
		}
	}
	if got := hits.Load() / 2; got != 3 {
		t.Fatalf("%d probes, want 3", got)
	}
}

func TestAResolverThatDoesNotAnswerIsNoMiss(t *testing.T) {
	doh := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "blocked", http.StatusForbidden)
	}))
	t.Cleanup(doh.Close)
	pool := x509.NewCertPool()
	pool.AddCert(doh.Certificate())
	oldURL, oldTLS := dohURL, probeTLS
	t.Cleanup(func() { dohURL, probeTLS = oldURL, oldTLS })
	dohURL, probeTLS = doh.URL+"/dns-query", &tls.Config{RootCAs: pool}

	start := time.Unix(1795000000, 0)
	at := start
	a := &arm{now: func() time.Time { return at }, public: true, probed: start}
	for i := 1; i <= 5; i++ {
		at = start.Add(time.Duration(i) * time.Minute)
		if ev := a.watch(context.Background(), "taji.example.ts.net"); ev != nil {
			t.Fatalf("at +%dm, the resolver refusing: %v", i, ev)
		}
	}
}

func TestAFailureIsAlsoWrittenToTheLog(t *testing.T) {
	var out, log bytes.Buffer
	e := &emitter{w: &out, log: &log}
	e.send(failed("broken", "status poll failed"))
	e.send(failed("broken", "status poll failed"))
	e.send(event{"resolving": "taji.example.ts.net"})
	if log.String() != "taji: broken: status poll failed\n" {
		t.Fatalf("log: %q", log.String())
	}
}

func TestTheStderrLogNeverHoldsTheAuthURL(t *testing.T) {
	var stderr bytes.Buffer
	ts := node(t.TempDir(), &stderr)
	if ts.UserLogf == nil {
		t.Fatal("tsnet's own log goes to log.Printf, the sign-in URL with it")
	}
	// tsnet's line every 5 s while signed out (printAuthURLLoop), and one of its plain lines.
	ts.UserLogf("To start this tsnet server, restart with TS_AUTHKEY set, or go to: %s", "https://login.tailscale.com/a/3f9c2b17e40d5a")
	ts.UserLogf("tsnet starting with hostname %q, varRoot %q", "taji", "/state/tailscale")
	if strings.Contains(stderr.String(), "login.tailscale.com") {
		t.Fatalf("stderr holds the sign-in URL: %q", stderr.String())
	}
	if !strings.Contains(stderr.String(), `tsnet starting with hostname "taji"`) {
		t.Fatalf("stderr lost a plain line: %q", stderr.String())
	}
}

func TestLostAndBrokenEndTheSidecar(t *testing.T) {
	for _, c := range []struct {
		ev   event
		ends bool
	}{
		{failed("lost", "taji.example.ts.net stopped answering from the internet"), true},
		{failed("broken", "status poll failed"), true},
		{failed("unanswered", "taji.example.ts.net did not answer from the internet"), false},
		{failed("signed_out", "logged out"), false},
		{event{"resolving": "taji.example.ts.net"}, false},
		{nil, false},
	} {
		if got := ends(c.ev); got != c.ends {
			t.Fatalf("%v: ends %v, want %v", c.ev, got, c.ends)
		}
	}
}

// slowNode stands in for tsnet's server: the first Close runs until released, as its listeners close first and its
// backend after; a later one returns at once, as tsnet's does.
type slowNode struct {
	closes            atomic.Int32
	started, released chan struct{}
}

func (n *slowNode) Close() error {
	if n.closes.Add(1) > 1 {
		return net.ErrClosed
	}
	close(n.started)
	<-n.released
	return nil
}

func TestTheFirstEndClosesTheNodeAndChoosesTheExit(t *testing.T) {
	var out bytes.Buffer
	n := &slowNode{started: make(chan struct{}), released: make(chan struct{})}
	exits := make(chan int, 4)
	e := &emitter{w: &out, node: n, exit: func(code int) { exits <- code }}
	go e.shut(0)
	<-n.started
	// While the node closes, its Funnel listener ends Serve and its LocalAPI fails the status poll.
	go e.fatal(net.ErrClosed)
	go e.report(failed("broken", "the local API is shut"))
	select {
	case code := <-exits:
		t.Fatalf("exit %d while the node still closes", code)
	case <-time.After(200 * time.Millisecond):
	}
	close(n.released)
	if code := <-exits; code != 0 {
		t.Fatalf("an asked end exits %d, want 0", code)
	}
	select {
	case code := <-exits:
		t.Fatalf("a second exit %d", code)
	case <-time.After(100 * time.Millisecond):
	}
	if got := out.String(); got != "" {
		t.Fatalf("an asked end sent %q", got)
	}
	if c := n.closes.Load(); c != 1 {
		t.Fatalf("the node closed %d times, want 1", c)
	}
}

func TestAnswersOverDoH(t *testing.T) {
	probe := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	t.Cleanup(probe.Close)
	probeAddr, port, err := net.SplitHostPort(probe.Listener.Addr().String())
	if err != nil {
		t.Fatal(err)
	}

	var answerJSON atomic.Value
	var dohHits atomic.Int32
	doh := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		dohHits.Add(1)
		if r.Header.Get("Accept") != "application/dns-json" {
			w.WriteHeader(http.StatusNotAcceptable)
			return
		}
		if r.URL.Query().Get("name") != "example.com" {
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		w.Header().Set("Content-Type", "application/dns-json")
		if r.URL.Query().Get("type") == "A" {
			io.WriteString(w, answerJSON.Load().(string))
			return
		}
		io.WriteString(w, `{"Status":0,"Answer":[]}`)
	}))
	t.Cleanup(doh.Close)

	pool := x509.NewCertPool()
	pool.AddCert(probe.Certificate())
	pool.AddCert(doh.Certificate())

	oldURL, oldPort, oldTLS := dohURL, probePort, probeTLS
	t.Cleanup(func() { dohURL, probePort, probeTLS = oldURL, oldPort, oldTLS })
	dohURL = doh.URL + "/dns-query"
	probePort = port
	probeTLS = &tls.Config{RootCAs: pool}

	t.Run("answer naming probe server", func(t *testing.T) {
		dohHits.Store(0)
		answerJSON.Store(fmt.Sprintf(`{"Status":0,"Answer":[{"name":"example.com.","type":5,"TTL":60,"data":"alias.example.com."},{"name":"alias.example.com.","type":1,"TTL":60,"data":%q}]}`, probeAddr))
		ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		defer cancel()
		if !answers(ctx, "example.com") {
			t.Fatal("answers = false, want true")
		}
		if dohHits.Load() != 2 {
			t.Fatalf("DoH queried %d times, want 2 (A and AAAA)", dohHits.Load())
		}
	})

	t.Run("empty answer", func(t *testing.T) {
		answerJSON.Store(`{"Status":0,"Answer":[]}`)
		ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		defer cancel()
		if answers(ctx, "example.com") {
			t.Fatal("answers = true, want false")
		}
	})

	t.Run("DoH server refuses", func(t *testing.T) {
		closed := httptest.NewTLSServer(http.NewServeMux())
		closed.Close()
		prev := dohURL
		dohURL = closed.URL + "/dns-query"
		defer func() { dohURL = prev }()
		ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		defer cancel()
		if answers(ctx, "example.com") {
			t.Fatal("answers = true, want false")
		}
	})
}
