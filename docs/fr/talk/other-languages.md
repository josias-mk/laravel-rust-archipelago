# Programmes dans d'autres langages

À la fin de cette page, `iam` délivre un jeton à la connexion et le reconnaît, et la passerelle, un
module Traefik écrit en Go, l'interroge et signe l'identité que les services acceptent.

Tout ce qui voyage entre les services est du JSON. Un programme en Go ou en Node prend part au
système sans bibliothèque Rust, en respectant les formats de cette page.

## iam délivre le jeton

À la connexion d'Ada, l'action d'`iam` génère un jeton et renvoie ce jeton au client. La table
`access_tokens` conserve seulement son empreinte SHA-256, l'identifiant d'Ada et la date d'expiration.
Le code de génération et cette table appartiennent à l'application `iam`.

Laravel Rust fournit `request.bearer_token()` pour lire le jeton d'une demande. Le contrat
`RequestGuard` permet d'écrire le contrôle qui retrouve l'utilisateur de cette demande. La passerelle
de l'exemple lit le jeton, demande à `iam` l'utilisateur associé et signe l'identité transmise aux
autres applications.

```rust
// services/iam/database/migrations/2026_12_03_000002_create_access_tokens_table.rs
use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("access_tokens", |table| {
            table.id();
            table.big_integer("user_id").index();
            table.string("token_hash").unique();
            table.timestamp("expires_at");
            table.timestamps();
        })
        .await
}
```

```rust
// services/iam/src/models/access_token.rs
use laravel::model::model;
use laravel::time::Timestamp;

#[model]
pub struct AccessToken {
    pub id: i64,
    pub user_id: i64,
    pub token_hash: String,
    pub expires_at: Timestamp,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
```

La durée de vie du jeton est un réglage, `IAM_TOKEN_TIME` (en secondes ; 2 592 000, soit 30 jours, par
défaut) :

```rust
// services/iam/src/config/tokens.rs
use laravel::config::Section;
use laravel::time::ExactDuration;

#[derive(Debug, Clone, Section)]
pub struct Tokens {
    // Token lifetime.
    #[env("IAM_TOKEN_TIME", seconds, default = 2_592_000)]
    pub time: ExactDuration,
}
```

```rust
// services/iam/src/actions/issue_token.rs
use hex::encode;
use laravel::model::create;
use laravel::str::random;
use sha2::{Digest, Sha256};

use crate::config::tokens::Tokens;
use crate::models::{AccessToken, User};

pub fn token_hash(token: &str) -> String {
    encode(Sha256::digest(token.as_bytes()))
}

pub async fn issue_token(user: &User) -> laravel::Result<String> {
    let token = random(40);
    let config = laravel::config();
    let expires_at = laravel::now().timestamp().checked_add(*config.section::<Tokens>().time)?;

    create!(AccessToken { user_id: user.id, token_hash: token_hash(&token), expires_at }).await?;

    Ok(token)
}
```

```rust
// services/iam/src/http/handlers/auth.rs
use laravel::hash::Password;
use laravel::prelude::*;
use serde::Serialize;

use crate::actions::issue_token::issue_token;
use crate::actions::register_user::register_user;
use crate::models::User;

#[laravel::input]
#[validate(anyone)]
pub struct RegisterRequest {
    #[validate(required, max_length(255))]
    pub name: String,
    #[validate(required, email, unique(User::email))]
    pub email: String,
    #[validate(required, password)]
    pub password: Password,
}

#[derive(Serialize)]
pub struct Registered {
    pub id: i64,
}

pub async fn register(
    Valid(input): Valid<RegisterRequest>,
) -> laravel::Result<(StatusCode, Json<Registered>)> {
    let user = register_user(&input).await?;

    Ok((StatusCode::CREATED, Json(Registered { id: user.id })))
}

#[laravel::input]
#[validate(anyone)]
pub struct LoginRequest {
    #[validate(required, email)]
    pub email: String,
    #[validate(required)]
    pub password: String,
}

#[derive(Serialize)]
pub struct LoggedIn {
    pub token: String,
}

pub async fn login(Valid(input): Valid<LoginRequest>) -> laravel::Result<Json<LoggedIn>> {
    let user = User::query().filter(User::email.eq(input.email.as_str())).first().await?;

    let Some(user) = user else {
        // Keep the same cost for unknown addresses to avoid disclosing account existence.
        laravel::hash::make(&input.password).await?;

        return Err(laravel::abort_with(401, "Identifiants incorrects."));
    };
    if !laravel::hash::check(&input.password, user.password.as_str()).await {
        return Err(laravel::abort_with(401, "Identifiants incorrects."));
    }

    Ok(Json(LoggedIn { token: issue_token(&user).await? }))
}
```

```rust
// services/iam/src/routes/api.rs
use laravel::http::middleware::Throttle;
use laravel::prelude::*;

use crate::http::handlers::auth;

pub fn routes(route: &mut Router) {
    route
        .post("/v1/register", auth::register)
        .middleware(Throttle::per_minute(6));
    route
        .post("/v1/login", auth::login)
        .middleware(Throttle::per_minute(6));
}
```

## iam reconnaît le jeton

La passerelle demande à `iam` quel utilisateur possède le jeton, par le message `FindUserByToken`. La réponse est
l'identifiant de l'utilisateur, ou rien (404) quand le jeton est inconnu ou périmé :

```rust
// common/src/iam/rpc/find_user_by_token.rs
use laravel::validation::Validate;
use archipelago::rpc::Message;
use serde::{Deserialize, Serialize};

use crate::foundation::enums::Service;

// The token's user; no answer for an unknown or expired token.
#[derive(Message, Serialize, Deserialize, Validate)]
#[rpc(service = Service::Iam.name(), answer = i64)]
pub struct FindUserByToken {
    #[validate(required)]
    pub token: String,
}
```

Quand `iam` trouve le jeton, il garde aussi la réponse pour la passerelle, jusqu'à la fin du jeton,
dans le magasin de cache `gateway` : le magasin `distributed` sur `gateway-cache`, un Redis que seule
la passerelle lit (`services/iam/src/config/cache.rs`). La passerelle y cherche d'abord le jeton et
n'appelle `iam` que s'il n'y est pas.

```rust
// services/iam/src/rpc/find_user_by_token.rs
use std::time::Duration;

use common::iam::IamCacheKey;
use common::iam::rpc::FindUserByToken;
use archipelago::rpc::answers;
use laravel::cache;

use crate::actions::issue_token::token_hash;
use crate::models::AccessToken;

#[answers]
pub async fn find_user_by_token(message: FindUserByToken) -> laravel::Result<Option<i64>> {
    let hash = token_hash(&message.token);
    let token = AccessToken::query()
        .filter(AccessToken::token_hash.eq(hash.clone()))
        .filter(AccessToken::expires_at.gt(laravel::now().timestamp()))
        .first()
        .await?;

    if let Some(token) = &token
        && let Err(error) = remember_for_gateway(&hash, token).await
    {
        tracing::warn!(%error, "gateway-cache didn't keep the answer; the gateway will ask iam again");
    }

    Ok(token.map(|token| token.user_id))
}

// The gateway reads the answer there next time, until the token ends.
async fn remember_for_gateway(hash: &str, token: &AccessToken) -> laravel::Result<()> {
    let left = token.expires_at.as_second() - laravel::now().timestamp().as_second();
    let Ok(left) = u64::try_from(left) else {
        return Ok(());
    };

    cache::store("gateway")?
        .put(IamCacheKey::token(hash).as_str(), token.user_id, Duration::from_secs(left))
        .await
}
```

`iam` déclare ce fichier dans `src/rpc/mod.rs` (`pub mod find_user_by_token;`) et `common` dans
`src/iam/rpc/mod.rs`, comme [`Grants`](/fr/talk/calls#iam-repond).

## Appeler un service

La passerelle signe son appel comme les services signent les leurs ([appels en HTTP](/fr/reference/rpc-http)).
En Go, l'appel entier tient dans un paquet :

```go
// gateway/plugins/auth/rpc/rpc.go
// Package rpc sends signed HTTP calls to laravel-archipelago-rpc-http.
package rpc

import (
	"bytes"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"strconv"
	"strings"
	"time"
)

// Client sends calls to Host and signs them with Secret.
type Client struct {
	Host   string
	Secret string
	HTTP   *http.Client
}

// Call returns the answer, or false for 404, refused or unreachable calls.
func (c Client) Call(service string, version int, message string, payload any, now time.Time) (json.RawMessage, bool) {
	path := fmt.Sprintf("/%s/rpc/%d/%s", service, version, message)

	body, err := json.Marshal(map[string]any{"payload": payload})
	if err != nil {
		return nil, false
	}

	id, ok := newCallID()
	if !ok {
		return nil, false
	}

	timestamp := strconv.FormatInt(now.Unix(), 10)
	// RetryGuard rejects calls received again with the same ID.
	context, err := json.Marshal(map[string]string{"call-id": id})
	if err != nil {
		return nil, false
	}

	mac := hmac.New(sha256.New, []byte(c.Secret))
	mac.Write([]byte(strings.Join([]string{timestamp, path, string(body), string(context)}, "\n")))

	request, err := http.NewRequest(http.MethodPost, strings.TrimRight(c.Host, "/")+path, bytes.NewReader(body))
	if err != nil {
		return nil, false
	}
	request.Header.Set("Content-Type", "application/json")
	request.Header.Set("Accept", "application/json")
	request.Header.Set("X-Rpc-Timestamp", timestamp)
	request.Header.Set("X-Rpc-Context", string(context))
	request.Header.Set("X-Rpc-Signature", hex.EncodeToString(mac.Sum(nil)))

	response, err := c.HTTP.Do(request)
	if err != nil {
		return nil, false
	}
	defer response.Body.Close()

	if response.StatusCode != http.StatusOK {
		return nil, false
	}

	var answer json.RawMessage
	if json.NewDecoder(response.Body).Decode(&answer) != nil {
		return nil, false
	}

	return answer, true
}

// newCallID creates a version 4 UUID.
func newCallID() (string, bool) {
	raw := make([]byte, 16)
	if _, err := rand.Read(raw); err != nil {
		return "", false
	}
	raw[6] = raw[6]&0x0f | 0x40
	raw[8] = raw[8]&0x3f | 0x80

	text := hex.EncodeToString(raw)

	return text[0:8] + "-" + text[8:12] + "-" + text[12:16] + "-" + text[16:20] + "-" + text[20:], true
}
```

## Signer l'identité

```go
// gateway/plugins/auth/trustedidentity/sign.go
// Package trustedidentity signs {sub, exp} using the gateway's shared secret.
package trustedidentity

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"time"
)

// Sign returns a signed identity valid for ttl from now.
func Sign(id int64, now time.Time, ttl time.Duration, secret string) (string, error) {
	encoded, err := json.Marshal(map[string]any{"sub": id, "exp": now.Add(ttl).Unix()})
	if err != nil {
		return "", err
	}

	payload := base64.RawURLEncoding.EncodeToString(encoded)
	mac := hmac.New(sha256.New, []byte(secret))
	mac.Write([]byte(payload))

	return payload + "." + hex.EncodeToString(mac.Sum(nil)), nil
}
```

## Le module de la passerelle

Le greffon d'authentification lit le jeton dans `Authorization: Bearer`, cherche son propriétaire dans
`gateway-cache`, puis le demande à `iam` s'il n'y est pas, et signe `X-Identity` avant de transmettre
la demande. Sans jeton ou avec un jeton inconnu, le greffon répond 401 avant de joindre l'application
visée. Le greffon retire l'en-tête `X-Identity` envoyé par le client avant d'ajouter l'identité signée.
Si `gateway-cache` ne répond pas, le greffon demande à `iam`.

```go
// gateway/plugins/auth/plugin.go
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
	// Where iam answers its messages over RPC, and the secret every service signs them with.
	Rpc       string `json:"rpc,omitempty"`
	RpcSecret string `json:"rpcSecret,omitempty"`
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
	if config.Rpc == "" || config.RpcSecret == "" || config.GatewaySecret == "" {
		return nil, errors.New("gatewayauth: rpc, rpcSecret and gatewaySecret are required")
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
		iam:    rpc.Client{Host: config.Rpc, Secret: config.RpcSecret, HTTP: &http.Client{Timeout: time.Duration(config.RpcTimeout) * time.Second}},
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
```

Le petit client Redis du greffon est dans `examples/gateway/plugins/auth/redis/client.go`.

Traefik charge le module et ses réglages, puis route : l'inscription et la connexion sont ouvertes, le
reste passe par `auth`. Seules les routes `/{service}/api` sont routées ; les routes d'appel
(`/{service}/rpc/…`) restent à l'intérieur.

```yaml
# gateway/traefik/traefik.yml
# Traefik static configuration: public entry point, route files and plugin.
entryPoints:
  web:
    address: ":8000"

providers:
  file:
    # Load routes and middleware from dynamic/.
    directory: ./dynamic

experimental:
  localPlugins:
    # gateway/plugins/auth, under plugins-local/src/github.com/acme/gatewayauth
    auth:
      moduleName: github.com/acme/gatewayauth
```

```yaml
# gateway/traefik/dynamic/middlewares.yml
# auth enables the plugin defined in gateway/plugins/auth.
http:
  middlewares:
    auth:
      plugin:
        auth:
          # iam address for FindUserByToken and shared RPC signing secret.
          rpc: {{ env "IAM_HOST" | default "http://127.0.0.1:9001" | quote }}
          rpcSecret: {{ env "RPC_SECRET" | quote }}
          gatewaySecret: {{ env "GATEWAY_SECRET" | quote }}
          # gateway-cache, where iam writes who owns a token
          redis: gateway-cache:6379
          redisUser: gateway
          redisPassword: {{ env "GATEWAY_CACHE_GATEWAY_PASSWORD" | quote }}
    # Applications receive /api/v1/ routes without the service-name prefix.
    strip-iam:
      stripPrefix:
        prefixes: ["/iam"]
    strip-notifications:
      stripPrefix:
        prefixes: ["/notifications"]
    strip-analytics:
      stripPrefix:
        prefixes: ["/analytics"]
```

```yaml
# gateway/traefik/dynamic/routers.yml
# Only /{service}/api routes are public; /{service}/rpc calls stay internal.
http:
  routers:
    # Registration and login do not require a signed identity.
    iam:
      rule: Method(`POST`) && (Path(`/iam/api/v1/register`) || Path(`/iam/api/v1/login`))
      middlewares: [strip-iam]
      service: iam
    analytics:
      rule: PathPrefix(`/analytics/api`)
      middlewares: [auth, strip-analytics]
      service: analytics
    notifications:
      rule: PathPrefix(`/notifications/api`)
      middlewares: [auth, strip-notifications]
      service: notifications

  services:
    iam:
      loadBalancer:
        servers: [{ url: {{ env "IAM_URL" | default "http://127.0.0.1:8001" | quote }} }]
    notifications:
      loadBalancer:
        servers: [{ url: {{ env "NOTIFICATIONS_URL" | default "http://127.0.0.1:8002" | quote }} }]
    analytics:
      loadBalancer:
        servers: [{ url: {{ env "ANALYTICS_URL" | default "http://127.0.0.1:8003" | quote }} }]
```

`gateway/plugins/auth/go.mod` et `.traefik.yml` déclarent le module (`github.com/acme/gatewayauth`).

## Un événement

```json
{
  "id": "0191f3c2-8a41-7c2e-9b55-3f1c7d0a4e88",
  "emitter": "iam",
  "name": "iam.user.registered",
  "payload": { "id": 42 },
  "headers": { "traceparent": "00-4bf92f3577b34da6a3ce929d0e0e4736-5e1c2f0a9b3d4e6f-01" },
  "emitted_at": "2026-12-02T09:14:03.512000Z",
  "recipients": [],
  "stream": "default",
  "version": 1
}
```

L'identifiant `id` reste le même quand le publisher réessaie l'envoi de cet événement. Le consumer,
qui reçoit les événements et lance les fonctions de traitement, utilise cet identifiant pour
reconnaître une nouvelle livraison et retrouver les traitements déjà enregistrés.

`headers` porte `traceparent` et `tracestate` (format W3C Trace Context) quand le service qui annonce
trace. Avec l'intercepteur `PropagateContext`, il porte aussi une clé `context.<nom>` par valeur du
contexte, dont la valeur est un texte JSON : `"context.locale": "\"fr\""`. Un programme écrit dans un
autre langage décode ce texte pour lire la valeur, et l'encode en JSON pour en envoyer une.

## Le flux Redis

| Élément | Valeur |
|---|---|
| clé du flux | `stream:{stream}`, `{stream}` étant le champ `stream` de l'enveloppe |
| publication | `XADD {clé} * envelope {json}` |
| lecture | un groupe au nom du programme |
| création du groupe | à partir de `0`, ou de `$` pour ne lire que les événements écrits ensuite |
| acquittement | `XACK` après traitement |

## Annoncer des lignes à copier

Un programme peut être le propriétaire d'une copie. Il annonce chaque changement :

```json
{
  "id": "0191f3c2-8a41-7c2e-9b55-3f1c7d0a4e88",
  "emitter": "iam",
  "name": "archipelago.shadow.changed",
  "payload": {
    "source": "users",
    "key": 42,
    "attributes": { "name": "Ada", "email": "ada@example.com", "updated_at": "2026-12-02T09:14:03Z" }
  },
  "headers": {},
  "emitted_at": "2026-12-02T09:14:03.512000Z",
  "recipients": [],
  "stream": "default",
  "version": 1
}
```

`source` est la table d'origine, `key` l'identifiant de la ligne et `attributes` les colonnes
copiées. Une suppression ajoute, à côté de `attributes`, un champ `deleted_at` : la date de la
suppression, qui sert à ignorer une annonce plus ancienne arrivée après elle.

## Les réponses gardées

Les réponses conservées sont stockées dans le Redis commun, en JSON du type de réponse du message,
par le magasin de cache `distributed`. La fonction qui envoie l'appel choisit une clé ; le magasin l'écrit
telle quelle, précédée de `DISTRIBUTED_CACHE_PREFIX`, vide par défaut. Une action qui modifie la
donnée efface la réponse correspondante pour forcer une nouvelle lecture :

```
GET iam:user:42   →   {"id":42,"name":"Ada"}
DEL iam:user:42
```
