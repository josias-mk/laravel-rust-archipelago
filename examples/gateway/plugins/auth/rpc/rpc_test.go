package rpc

import (
	"crypto/ed25519"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strconv"
	"testing"
	"time"
)

// newGateway is a client calling as the gateway, with a key drawn for the test.
func newGateway(t *testing.T, server *httptest.Server) (Client, ed25519.PublicKey) {
	public, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	client, err := NewClient(server.URL, "gateway", hex.EncodeToString(private.Seed()), server.Client())
	if err != nil {
		t.Fatal(err)
	}

	return client, public
}

func TestSignsTheCallAsTheServicesVerifyIt(t *testing.T) {
	now := time.Unix(1794050000, 0)
	var path, body string
	var header http.Header

	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		raw, _ := io.ReadAll(r.Body)
		path, body, header = r.URL.Path, string(raw), r.Header
		w.Write([]byte("42"))
	}))
	defer server.Close()

	client, public := newGateway(t, server)
	answer, ok := client.Call("iam", 1, "find-user-by-token", map[string]any{"token": "k3J"}, now)

	if !ok || string(answer) != "42" {
		t.Fatalf("answer = %q, %v; want 42", answer, ok)
	}
	if path != "/iam/rpc/1/find-user-by-token" {
		t.Errorf("path = %q", path)
	}
	if body != `{"payload":{"token":"k3J"}}` {
		t.Errorf("body = %q", body)
	}
	if header.Get("X-Rpc-Caller") != "gateway" {
		t.Errorf("caller = %q", header.Get("X-Rpc-Caller"))
	}
	if header.Get("X-Rpc-Timestamp") != strconv.FormatInt(now.Unix(), 10) {
		t.Errorf("timestamp = %q", header.Get("X-Rpc-Timestamp"))
	}

	var context map[string]string
	if err := json.Unmarshal([]byte(header.Get("X-Rpc-Context")), &context); err != nil || len(context["call-id"]) != 36 {
		t.Errorf("context = %q, want a call-id", header.Get("X-Rpc-Context"))
	}

	signature, _ := hex.DecodeString(header.Get("X-Rpc-Signature"))
	signed := Signed("gateway", header.Get("X-Rpc-Timestamp"), path, []byte(body), []byte(header.Get("X-Rpc-Context")))
	if !ed25519.Verify(public, signed, signature) {
		t.Error("iam must check the signature with the gateway's verifying key")
	}
}

// The same vector as the Rust package's test: Go and Rust sign the same bytes.
func TestSignsTheBytesTheRustPackageSigns(t *testing.T) {
	seed, _ := hex.DecodeString("1111111111111111111111111111111111111111111111111111111111111111")
	signed := Signed("gateway", "1794050000", "/iam/rpc/1/find-user-by-token", []byte(`{"payload":{"token":"k3J"}}`), []byte(`{"call-id":"a"}`))
	want := "a434275b84e45a79acd61b4632060842d59eb058a74c8145d29ee6c8d7a48f59c3fc680ce736f8c28d501101adab4a514feedcbf64503b8819b21983a8741009"

	if got := hex.EncodeToString(ed25519.Sign(ed25519.NewKeyFromSeed(seed), signed)); got != want {
		t.Errorf("signature = %s, want %s", got, want)
	}
}

func TestAWrongSignKeyIsRefusedAtTheStart(t *testing.T) {
	for _, key := range []string{"", "not-hex", "1111"} {
		if _, err := NewClient("http://iam", "gateway", key, http.DefaultClient); err == nil {
			t.Errorf("the key %q must be refused", key)
		}
	}
}

func TestAnswers404AsNothing(t *testing.T) {
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusNotFound)
	}))
	defer server.Close()

	client, _ := newGateway(t, server)

	if _, ok := client.Call("iam", 1, "find-user-by-token", map[string]any{"token": "never-given"}, time.Now()); ok {
		t.Error("a 404 means iam knows no such token")
	}
}

func TestEachCallHasANewCallID(t *testing.T) {
	seen := map[string]bool{}

	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		seen[r.Header.Get("X-Rpc-Context")] = true
		w.Write([]byte("1"))
	}))
	defer server.Close()

	client, _ := newGateway(t, server)
	client.Call("iam", 1, "find-user-by-token", map[string]any{"token": "k3J"}, time.Now())
	client.Call("iam", 1, "find-user-by-token", map[string]any{"token": "k3J"}, time.Now())

	if len(seen) != 2 {
		t.Errorf("each call has its own call-id: got %d distinct contexts for 2 calls", len(seen))
	}
}
