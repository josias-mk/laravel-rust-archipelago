// Package gatewayauth is a Traefik middleware that authenticates each request once, at the gateway, and sends
// the service the X-Identity it trusts.
//
// The client's token is opaque: iam answers which user it opens, over RPC (the message FindUserByToken).
// iam writes that answer in gateway-cache under the token's SHA-256, for as long as the token lives at most;
// the gateway reads it there first, and asks iam only when the token isn't there. The gateway signs
// `{sub, exp}` with its own secret.
package gatewayauth

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"net/http"
	"strings"
	"time"

	"github.com/acme/gatewayauth/redis"
	"github.com/acme/gatewayauth/rpc"
	"github.com/acme/gatewayauth/trustedidentity"
)

// Config is the middleware's settings, from Traefik's dynamic configuration.
type Config struct {
	// Where iam answers RPC calls, the name the gateway calls under (its SERVICE_NAME) and the key it signs
	// with (its RPC_SIGN_KEY), whose other half iam holds as RPC_GATEWAY_VERIFY_KEY.
	Rpc        string `json:"rpc,omitempty"`
	RpcCaller  string `json:"rpcCaller,omitempty"`
	RpcSignKey string `json:"rpcSignKey,omitempty"`
	// The secret that signs X-Identity, the same in every service (GATEWAY_SECRET).
	GatewaySecret string `json:"gatewaySecret,omitempty"`
	Header        string `json:"header,omitempty"`
	// Seconds an X-Identity lives.
	IdentityTTL int `json:"identityTtl,omitempty"`
	// Seconds the gateway waits for iam.
	RpcTimeout int `json:"rpcTimeout,omitempty"`
	// gateway-cache, which iam writes and the gateway reads; empty for no cache.
	Redis         string `json:"redis,omitempty"`
	RedisUser     string `json:"redisUser,omitempty"`
	RedisPassword string `json:"redisPassword,omitempty"`
	RedisDatabase int    `json:"redisDatabase,omitempty"`
	// Seconds the gateway waits for gateway-cache.
	RedisTimeout int `json:"redisTimeout,omitempty"`
	// The prefix of the keys, followed by the token's SHA-256; the same in iam (IamCacheKey::token).
	TokenKey string `json:"tokenKey,omitempty"`
}

// CreateConfig gives the defaults.
func CreateConfig() *Config {
	return &Config{Header: "X-Identity", IdentityTTL: 60, RpcTimeout: 3, RedisTimeout: 1, TokenKey: "iam:token:"}
}

type auth struct {
	next   http.Handler
	config *Config
	iam    rpc.Client
	cache  *redis.Server
}

// New builds the middleware.
func New(_ context.Context, next http.Handler, config *Config, _ string) (http.Handler, error) {
	if config.Rpc == "" || config.RpcCaller == "" || config.RpcSignKey == "" || config.GatewaySecret == "" {
		return nil, errors.New("gatewayauth: rpc, rpcCaller, rpcSignKey and gatewaySecret are required")
	}

	iam, err := rpc.NewClient(config.Rpc, config.RpcCaller, config.RpcSignKey, &http.Client{Timeout: time.Duration(config.RpcTimeout) * time.Second})
	if err != nil {
		return nil, err
	}

	var cache *redis.Server
	if config.Redis != "" {
		cache = &redis.Server{
			Address:  config.Redis,
			User:     config.RedisUser,
			Password: config.RedisPassword,
			Database: config.RedisDatabase,
			Timeout:  time.Duration(config.RedisTimeout) * time.Second,
		}
	}

	return &auth{
		next:   next,
		config: config,
		iam:    iam,
		cache:  cache,
	}, nil
}

func (a *auth) ServeHTTP(rw http.ResponseWriter, req *http.Request) {
	// The client's own X-Identity is never trusted.
	req.Header.Del(a.config.Header)

	identity := a.identity(req.Header.Get("Authorization"))
	if identity == "" {
		rw.WriteHeader(http.StatusUnauthorized)
		return
	}

	req.Header.Set(a.config.Header, identity)
	a.next.ServeHTTP(rw, req)
}

func (a *auth) identity(authorization string) string {
	token := strings.TrimPrefix(authorization, "Bearer ")
	if token == "" || token == authorization {
		return ""
	}

	id, ok := a.cached(token)
	if !ok {
		answer, ok := a.iam.Call("iam", 1, "find-user-by-token", map[string]any{"token": token}, time.Now())
		if !ok || json.Unmarshal(answer, &id) != nil {
			return ""
		}
	}

	identity, err := trustedidentity.Sign(id, time.Now(), time.Duration(a.config.IdentityTTL)*time.Second, a.config.GatewaySecret)
	if err != nil {
		return ""
	}

	return identity
}

// cached reads the user iam wrote for token in gateway-cache; an unreachable cache counts as a miss.
func (a *auth) cached(token string) (int64, bool) {
	if a.cache == nil {
		return 0, false
	}

	hash := sha256.Sum256([]byte(token))
	value, found, err := a.cache.Get(a.config.TokenKey + hex.EncodeToString(hash[:]))
	if err != nil || !found {
		return 0, false
	}

	var id int64
	if json.Unmarshal([]byte(value), &id) != nil {
		return 0, false
	}

	return id, true
}
