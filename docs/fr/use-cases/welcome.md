# Accueillir un nouvel inscrit

## Le besoin

Quand Ada s'inscrit chez `iam`, `notifications` lui envoie un mail de bienvenue, dans sa langue. `iam` ne
doit pas connaître `notifications`, et le mail doit partir même si `iam` est arrêté entre-temps.
Livrée deux fois, l'inscription ne doit pas envoyer deux mails.

```
iam                         flux                        notifications
 │                            │                               │
 │  une transaction : Ada,    │                               │
 │  l'annonce de sa copie,    │                               │
 │  UserRegistered            │                               │
 │                            │                               │
 │  après la validation :     │                               │
 │  l'annonce de la copie ───►│                               │
 │  UserRegistered ──────────►│                               │
 │                            │  l'annonce ──────────────────►│  le paquet écrit la copie d'Ada
 │                            │  UserRegistered ─────────────►│  send_welcome lit Ada dans la copie
 │                            │                               │  et met le mail en file
```

## Ce que le paquet fournit

- **Un événement** annoncé dans la transaction d'inscription, envoyé après sa validation
  ([événements](/fr/talk/events)).
- **La copie des utilisateurs** chez `notifications`, pour lire le nom, l'adresse et la langue d'Ada
  sans appeler `iam` ([copies](/fr/talk/copies)).
- **`HandleOnce`**, qui écarte une seconde livraison du même événement.

## Les étapes

**1. `iam` annonce l'inscription.** L'action écrit Ada et annonce `UserRegistered` dans la même
transaction. Le modèle `User` porte `#[shadowed(UserShadow)]` : sa création annonce aussi la copie
d'Ada, avant l'événement, sur le même flux.

```rust
db::transaction(async |_tx| {
    let user = create!(User { name, email, password, locale }).await?;
    UserRegistered { user_id: user.id }.emit().await?;

    Ok(user)
})
.await
```

**2. `notifications` garde la copie.** Une ligne de configuration suffit :
`keep::<UserShadow>()`. Le consommateur écrit la copie d'Ada avant de traiter `UserRegistered`.

**3. `notifications` envoie le mail.** Le handler lit Ada dans la copie et met le mail en file dans la
même transaction que la notification qu'il enregistre :

```rust
#[stream_handler(interceptors = [HandleOnce])]
pub async fn send_welcome(event: UserRegistered) -> laravel::Result<()> {
    let user = UserShadow::find_or_fail(event.user_id).await?;

    mail::to(&user.email)
        .queue(Welcome { name: user.name.clone(), locale: user.locale })
        .await
}
```

Pour garder l'ordre copie puis inscription avec plusieurs processus de `notifications`, activez
`EVENT_STREAM_CONSUMER_SINGLE_ACTIVE=true`.

## Le code complet

Dans le dépôt : `examples/services/iam/src/actions/register_user.rs`,
`examples/services/notifications/src/handlers/send_welcome.rs` et
`examples/services/notifications/src/config/archipelago.rs`.
