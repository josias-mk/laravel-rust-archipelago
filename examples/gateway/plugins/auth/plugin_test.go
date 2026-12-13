package gatewayauth

import (
	"context"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/acme/gatewayauth/redis/redistest"
)

// iam answers 42 for Ada's token and 404 for any other
func iam(t *testing.T) *httptest.Server {
	return httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/iam/rpc/1/find-user-by-token" {
			t.Errorf("the gateway asks iam %q", r.URL.Path)
		}
		body, _ := io.ReadAll(r.Body)

		if string(body) == `{"payload":{"token":"ada-token"}}` {
			w.Write([]byte("42"))
			return
		}
		w.WriteHeader(http.StatusNotFound)
	}))
}

// the gateway in front of a service that notes the request it receives
func gateway(t *testing.T, host string, reached **http.Request) http.Handler {
	config := CreateConfig()
	config.Rpc, config.RpcSecret, config.GatewaySecret = host, "a-secret", "another-secret"

	handler, err := New(context.Background(), http.HandlerFunc(func(_ http.ResponseWriter, r *http.Request) { *reached = r }), config, "auth")
	if err != nil {
		t.Fatal(err)
	}

	return handler
}

func TestAServiceIsReachedWithTheIdentityOfTheTokenOwner(t *testing.T) {
	server := iam(t)
	defer server.Close()
	var reached *http.Request

	request := httptest.NewRequest(http.MethodGet, "/analytics/api/v1/metrics", nil)
	request.Header.Set("Authorization", "Bearer ada-token")
	// the client's own X-Identity is replaced, never forwarded
	request.Header.Set("X-Identity", "forged")
	response := httptest.NewRecorder()

	gateway(t, server.URL, &reached).ServeHTTP(response, request)

	if reached == nil {
		t.Fatalf("the request stopped at the gateway with %d", response.Code)
	}

	payload, signature, found := strings.Cut(reached.Header.Get("X-Identity"), ".")
	if !found {
		t.Fatalf("X-Identity = %q, want {payload}.{signature}", reached.Header.Get("X-Identity"))
	}

	mac := hmac.New(sha256.New, []byte("another-secret"))
	mac.Write([]byte(payload))
	if signature != hex.EncodeToString(mac.Sum(nil)) {
		t.Error("X-Identity is signed with the gateway's secret")
	}

	decoded, _ := base64.RawURLEncoding.DecodeString(payload)
	var claims map[string]int64
	if err := json.Unmarshal(decoded, &claims); err != nil || claims["sub"] != 42 {
		t.Errorf("claims = %s, want sub 42", decoded)
	}
}

func TestWithoutAKnownTokenTheServiceIsNeverReached(t *testing.T) {
	server := iam(t)
	defer server.Close()

	for name, authorization := range map[string]string{"no header": "", "not a bearer": "Basic abc", "unknown token": "Bearer never-given"} {
		var reached *http.Request

		request := httptest.NewRequest(http.MethodGet, "/analytics/api/v1/metrics", nil)
		if authorization != "" {
			request.Header.Set("Authorization", authorization)
		}
		response := httptest.NewRecorder()
		gateway(t, server.URL, &reached).ServeHTTP(response, request)

		if response.Code != http.StatusUnauthorized || reached != nil {
			t.Errorf("%s: got %d, reached %v; want 401 and the service never reached", name, response.Code, reached != nil)
		}
	}
}

func TestTheGatewayDoesNotStartWithoutItsSecrets(t *testing.T) {
	if _, err := New(context.Background(), http.NotFoundHandler(), CreateConfig(), "auth"); err == nil {
		t.Error("a gateway without rpc, rpcSecret and gatewaySecret must not start")
	}
}

func TestATokenIamWroteInGatewayCacheReachesTheServiceWithoutAskingIam(t *testing.T) {
	asked := 0
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		asked++
		w.WriteHeader(http.StatusNotFound)
	}))
	defer server.Close()

	hash := sha256.Sum256([]byte("ada-token"))
	cache := redistest.Serve(t, map[string]string{"0:iam:token:" + hex.EncodeToString(hash[:]): "42"})

	config := CreateConfig()
	config.Rpc, config.RpcSecret, config.GatewaySecret = server.URL, "a-secret", "another-secret"
	config.Redis, config.RedisUser, config.RedisPassword = cache, "gateway", "a-password"
	var reached *http.Request
	handler, err := New(context.Background(), http.HandlerFunc(func(_ http.ResponseWriter, r *http.Request) { reached = r }), config, "auth")
	if err != nil {
		t.Fatal(err)
	}

	request := httptest.NewRequest(http.MethodGet, "/analytics/api/v1/metrics", nil)
	request.Header.Set("Authorization", "Bearer ada-token")
	handler.ServeHTTP(httptest.NewRecorder(), request)

	if reached == nil || asked != 0 {
		t.Fatalf("reached %v, iam asked %d times; want the service reached and iam never asked", reached != nil, asked)
	}

	payload, _, _ := strings.Cut(reached.Header.Get("X-Identity"), ".")
	decoded, _ := base64.RawURLEncoding.DecodeString(payload)
	var claims map[string]int64
	if err := json.Unmarshal(decoded, &claims); err != nil || claims["sub"] != 42 {
		t.Errorf("claims = %s, want sub 42", decoded)
	}
}

func TestATokenMissingFromGatewayCacheIsAskedToIam(t *testing.T) {
	server := iam(t)
	defer server.Close()

	config := CreateConfig()
	config.Rpc, config.RpcSecret, config.GatewaySecret = server.URL, "a-secret", "another-secret"
	config.Redis, config.RedisUser = redistest.Serve(t, map[string]string{}), "gateway"
	var reached *http.Request
	handler, err := New(context.Background(), http.HandlerFunc(func(_ http.ResponseWriter, r *http.Request) { reached = r }), config, "auth")
	if err != nil {
		t.Fatal(err)
	}

	request := httptest.NewRequest(http.MethodGet, "/analytics/api/v1/metrics", nil)
	request.Header.Set("Authorization", "Bearer ada-token")
	handler.ServeHTTP(httptest.NewRecorder(), request)

	if reached == nil {
		t.Fatal("iam knows Ada's token: the service must be reached")
	}
}
