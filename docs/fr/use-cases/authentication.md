# Authentifier à l'entrée

## Le besoin

Le client envoie un jeton avec chaque demande. Seule la passerelle doit le vérifier : les services ne
lisent jamais le jeton, et ils font confiance à l'identité que la passerelle leur transmet.

```
client               passerelle (Go)                iam                   analytics
  │                        │                         │                        │
  │  Bearer <jeton> ──────►│                         │                        │
  │                        │  FindUserByToken ──────►│                        │
  │                        │◄──────────── 42 ────────┤                        │
  │                        │  (rien pour un jeton inconnu)                    │
  │                        │                         │                        │
  │                        │  la demande, avec X-Identity signé ─────────────►│
  │                        │                         │                        │  vérifie la signature,
  │                        │                         │                        │  trouve Ada dans sa copie
```

## Ce que le paquet fournit

- **Un appel** depuis un programme écrit en Go : le format signé d'un appel est documenté
  ([un appel écrit dans un autre langage](/fr/reference/rpc-http#un-appel-ecrit-dans-un-autre-langage)).
- **Une réponse gardée** dans un Redis que lit la passerelle, pour ne pas appeler `iam` à chaque demande
  ([garder une réponse](/fr/talk/calls#garder-une-reponse)).
- **La copie des utilisateurs** chez chaque service, pour retrouver l'utilisateur sans appeler `iam`
  ([copies](/fr/talk/copies)).

La signature de `X-Identity` et la vérification dans chaque service sont écrites par le projet, pas par
le paquet.

## Les étapes

**1. `iam` répond à `FindUserByToken`.** Le message donne le jeton, la réponse est l'identifiant de son
propriétaire, ou `None` pour un jeton inconnu ou expiré :

```rust
#[derive(Message, Serialize, Deserialize, Validate)]
#[rpc(service = "iam", answer = i64)]
pub struct FindUserByToken {
    #[validate(required)]
    pub token: String,
}
```

Chez `iam`, la fonction qui y répond garde aussi la réponse dans le Redis de la passerelle, jusqu'à la
fin du jeton : la passerelle la lira directement la fois suivante.

**2. La passerelle vérifie le jeton.** Elle lit d'abord la réponse gardée ; sinon, elle envoie
`FindUserByToken` à `iam`, signé sous le nom `gateway` avec son `RPC_SIGN_KEY` ; `iam` le vérifie avec
`RPC_GATEWAY_VERIFY_KEY`, et `FindUserByToken` n'accepte que la passerelle. Pour un propriétaire trouvé, elle signe
`X-Identity` avec `GATEWAY_SECRET` : un contenu `{sub, exp}` en base64url, suivi de sa signature
HMAC-SHA256.

**3. Chaque service retrouve l'utilisateur.** Un garde Laravel Rust (`RequestGuard`) vérifie la
signature de `X-Identity`, puis cherche l'utilisateur dans la copie :

```rust
impl RequestGuard for TrustedIdentity {
    type User = UserShadow;

    async fn user(&self, request: &Request) -> laravel::Result<Option<UserShadow>> {
        let Some(id) = request.header("x-identity").and_then(verified_user_id) else {
            return Ok(None);
        };

        UserShadow::find(id).await
    }
}
```

Une route se protège avec `Authenticate::via::<TrustedIdentity>()`.

| Demande à `analytics` | Réponse |
|---|---|
| sans `X-Identity`, faux ou périmé | 401 |
| utilisateur absent de la copie | 401 |
| identité valide | la demande continue, avec l'utilisateur trouvé |

## Le code complet

Dans le dépôt : `examples/gateway/plugins/auth` (la passerelle en Go),
`examples/services/iam/src/rpc/find_user_by_token.rs` et
`examples/common/src/foundation/auth` (la signature et le garde).
