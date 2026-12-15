# Contrôler l'accès par rôle

## Le besoin

`analytics` n'affiche ses chiffres qu'à un utilisateur qui a la permission `analytics.signups.read`.
Les rôles et leurs permissions appartiennent à `iam`. `analytics` doit donc les lui demander, sans
l'appeler à chaque demande, et voir tout de suite un rôle retiré.

```
analytics                      Redis commun                       iam
    │                               │                              │
    │  iam:grants:42 ? ────────────►│                              │
    │                               │                              │
    │  trouvée :                    │                              │
    │◄────── les permissions ───────┤                              │
    │                               │                              │
    │  absente :                    │                              │
    │  Grants { user_id: 42 } ────────────────────────────────────►│
    │◄─────────────────────────────────────── les permissions ─────┤
    │  les garde 7 jours ──────────►│                              │
    │                               │                              │
    │                               │     les rôles d'Ada changent │
    │                               │◄── efface iam:grants:42 ─────┤
```

## Ce que le paquet fournit

- **Un appel** : le message `Grants` et la fonction `#[answers]` d'`iam` ([appels](/fr/talk/calls)).
- **Une réponse gardée** sous une clé que l'appelant et `iam` partagent, sans préfixe d'application
  ([garder une réponse](/fr/talk/calls#garder-une-reponse)).

La politique d'autorisation est celle de Laravel Rust.

## Les étapes

**1. Une clé commune.** `iam` publie dans la bibliothèque commune la fonction qui fabrique la clé de la
réponse, pour que l'appelant qui garde et `iam` qui efface utilisent la même : `iam:grants:42`.

**2. `analytics` demande et garde.** Les permissions d'un utilisateur sont gardées 7 jours :

```rust
let grants = rpc::send(Grants { user_id })
    .remember(IamCacheKey::grants(user_id).as_str(), 7.days())
    .await?
    .unwrap_or_default();

let allowed = grants.iter().any(|granted| granted == "analytics.signups.read");
```

**3. Une politique décide.** La politique de lecture des statistiques autorise l'utilisateur quand la
liste contient la permission, et refuse sinon avec 403.

**4. `iam` efface la réponse quand les rôles changent.** L'action qui donne ou retire un rôle efface la
réponse gardée de l'utilisateur ; la demande suivante d'`analytics` redemande à `iam` :

```rust
user.roles().attach(role_id).await?;
cache::store("distributed")?.forget(IamCacheKey::grants(user.id).as_str()).await?;
```

| Demande à `analytics` | Réponse |
|---|---|
| permission tenue | 200 |
| permission absente | 403 |
| `iam` arrêté, réponse déjà gardée | 200 |
| `iam` arrêté, rien de gardé | 503 |

## Le code complet

Dans le dépôt : `examples/common/src/iam/services/iam_client.rs`,
`examples/services/analytics/src/policies/signup.rs` et
`examples/services/iam/src/actions/assign_role.rs`.
