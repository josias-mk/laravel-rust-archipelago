# Garder une copie des données d'un autre service

À la fin de cette page, vous savez garder dans la base d'un service une copie des données d'un autre,
la lire, choisir ce qu'elle garde et la réparer.

Une copie est une table, dans la base d'un service, qui reprend les champs partagés des données d'un
autre service. Le paquet la tient à jour à partir des annonces de ce service. Le service lit alors ces
données chez lui, même quand l'autre est arrêté. Dans le projet d'exemple, `notifications` garde une
copie des utilisateurs d'`iam` pour préparer le mail de bienvenue d'Ada.

```
iam                         flux                        notifications
 │                            │                               │
 │  Ada est enregistrée,      │                               │
 │  modifiée ou supprimée     │                               │
 │                            │                               │
 │  annonce les colonnes ────►│                               │
 │  partagées d'Ada           │                               │
 │                            │  le consumer la reçoit ──────►│
 │                            │                               │  le paquet écrit Ada
 │                            │                               │  dans la table iam_users
```

## Désigner les champs partagés

Rien n'est copié sans être nommé : le service qui possède les données annonce les colonnes de la copie,
et seulement elles. Chez `iam`, le mot de passe et les jetons ne sortent pas.

```rust
use common::foundation::enums::Locale;
use common::iam::shadows::UserShadow;
use laravel::auth::{Authenticatable, RememberToken};
use laravel::hash::PasswordHash;
use laravel::model::{BelongsToMany, model};
use laravel::time::Timestamp;
use archipelago::shadow::shadowed;

use crate::models::Role;

#[shadowed(UserShadow)]
#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    // Locale recorded at registration.
    pub locale: Locale,
    pub email_verified_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to_many]
    pub roles: BelongsToMany<Role>,
}
```

Quand l'action d'inscription crée Ada, le paquet émet l'annonce des champs partagés dans la même
transaction. Les modifications et la suppression du modèle `User` déclenchent aussi les annonces
nécessaires à la copie. La marque `#[shadowed]` relie ces opérations aux événements de modèle
`Created`, `Updated` et `Deleted<User>` de Laravel Rust, avec `#[listener(at_dispatch)]` pour intervenir
dans la transaction d'écriture. Une colonne déclarée dans la copie mais absente de `User` empêche
`iam` de démarrer.

## La forme de la copie

Le service qui possède les données la décrit une fois, avec sa table, pour tous les services qui
voudront la garder. Chez `iam` :

```rust
mod user_shadow;

pub use user_shadow::UserShadow;
```

```rust
use laravel::auth::Authenticatable;
use laravel::hash::PasswordHash;
use laravel::model::model;
use laravel::time::Timestamp;
use archipelago::shadow::shadow;

use crate::foundation::enums::{Locale, Service};

#[shadow(service = Service::Iam.name(), source = "users", migrations = "src/iam/database/shadows/users")]
#[model(table = "iam_users")]
pub struct UserShadow {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub locale: Locale,
    pub email_verified_at: Option<Timestamp>,
    pub created_at: Timestamp,
    // Source timestamp: ignore announcements older than the stored row.
    pub updated_at: Timestamp,
}

// The request user authenticates through iam; this copy has no password or token.
impl Authenticatable for UserShadow {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}
```

La copie sert aussi d'utilisateur d'une demande : `analytics`, qui la garde comme `notifications`, y
trouve la personne nommée par `X-Identity` ([authentification](/fr/use-cases/authentication)).
Laravel Rust admet un utilisateur sans mot de passe, quand il s'est identifié ailleurs.

`analytics` utilise aussi la date de création conservée dans cette copie pour calculer les
inscriptions par heure. Cette date vient d'`iam`, pas du moment où la copie est reçue.

```rust
use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("iam_users", |table| {
            table.big_integer("id").primary();
            table.string("name");
            table.string("email");
            table.string("locale");
            table.timestamp("email_verified_at").nullable();
            table.timestamp("created_at");
            table.timestamp("updated_at");
        })
        .await
}
```

## Conserver la copie

Le service qui garde la copie la déclare par une ligne dans son
[fichier de configuration](/fr/reference/configuration#le-fichier-de-configuration).
`laravel migrate` crée alors la table, et `stream:consume` la tient à jour.

```rust
use common::iam::shadows::UserShadow;
use laravel::config::{Config, Env};
use archipelago::config::Archipelago;

pub fn archipelago(config: &mut Config, _env: &Env) {
    // notifications keeps a copy of iam's users.
    config.section_mut::<Archipelago>().keep::<UserShadow>();
}
```

## Lire la copie

La copie se lit comme n'importe quel modèle, et ne s'écrit pas : seul le paquet y écrit, à partir des
annonces du propriétaire. Le handler [`send_welcome`](/fr/talk/events#traiter) de `notifications`
y lit Ada avec `UserShadow::find_or_fail(event.user_id)`, puis lui écrit dans la langue qu'elle avait à
son inscription, que la copie garde comme son nom et son adresse.

L'action d'inscription crée le modèle `User` avant d'émettre `UserRegistered`. Le paquet annonce donc
la copie d'Ada avant l'événement d'inscription, dans la même transaction et sur le même flux.
Avec un seul lecteur, le consommateur traite l'annonce de copie avant d'appeler `send_welcome`.
Pour maintenir cet ordre avec plusieurs processus de `notifications`, activez
`EVENT_STREAM_CONSUMER_SINGLE_ACTIVE=true` : le transport réserve alors la lecture à un seul processus
à la fois ([lecture Redis](/fr/reference/stream-redis#un-ou-plusieurs-lecteurs)).

## Ce que la copie refuse

- Enregistrer ou supprimer un `UserShadow` renvoie une erreur : seul le paquet écrit la copie.
- Les écritures en masse (`update!` ou `delete` sur une requête) échappent à ce refus, parce que
  Laravel Rust n'exécute alors aucune protection de modèle. N'en faites pas sur une copie.

## Suppressions et retards

Chaque ligne a une version, que le paquet compare : une annonce plus ancienne que la ligne gardée est
ignorée. Par défaut, la version est `updated_at`, la date de la source que la copie garde ; une copie
sans `updated_at` n'a pas de version. Dans ce cas, le traitement de synchronisation applique les
valeurs de chaque annonce reçue sans comparer les dates.

Un utilisateur supprimé chez `iam` est retiré de la copie. Laravel Rust n'ayant pas de suppression
logique, le paquet retient la date du retrait dans une table à lui, `shadow_removals`, créée par
`migrate` chez un service qui garde une copie : une annonce plus ancienne que le retrait ne fait pas
réapparaître la ligne. Pour une suppression, la version est la plus récente des deux dates, `updated_at`
et la date du retrait.

## Choisir ce que la copie garde

Le propriétaire annonce toutes ses lignes, à tous les services qui gardent sa copie. Chacun de ces
services peut décider, ligne par ligne, ce qu'il en garde : c'est le rôle d'un `Keeper`. Il reprend la
copie telle qu'elle est déclarée (ses colonnes, sa table, sa migration) et ajoute ses propres règles :

| Méthode | Ce qu'elle décide | Sans elle |
|---|---|---|
| `should_be_shadowed(ligne)` | si la ligne est gardée ; une ligne refusée n'est pas écrite, et quitte la copie si elle y était | toutes les lignes sont gardées |
| `version(ligne)` | la version comparée à celle de la ligne gardée : une annonce plus ancienne est ignorée | `updated_at` en millisecondes, si la copie l'a |
| `before_sync(ligne, précédente)` | les valeurs que la copie calcule elle-même avant l'écriture, que le propriétaire n'annonce pas | aucune |

`keep::<UserShadow>()` garde la copie avec les règles par défaut. Un service passe son `Keeper` à la
place : `keep::<MailableUsers>()`.

Par exemple, un service qui n'écrit qu'aux utilisateurs ayant vérifié leur adresse ne garde que ceux-là :

```rust
use common::iam::shadows::UserShadow;
use archipelago::shadow::Keeper;

// iam's user copy filtered to users eligible for email.
pub struct MailableUsers;

impl Keeper for MailableUsers {
    type Shadow = UserShadow;

    fn should_be_shadowed(user: &UserShadow) -> bool {
        user.email_verified_at.is_some()
    }
}
```

```rust
use laravel::config::{Config, Env};
use archipelago::config::Archipelago;

use crate::shadows::mailable_users::MailableUsers;

pub fn archipelago(config: &mut Config, _env: &Env) {
    config.section_mut::<Archipelago>().keep::<MailableUsers>();
}
```

`UserShadow` a pour cela le champ `email_verified_at`, que `User` a aussi.

## Réagir quand la copie change

Le paquet écrit la copie par des écritures de modèle : Laravel Rust lance alors `Created`, `Updated` et
`Deleted<UserShadow>`, qu'un `#[listener]` du service écoute comme pour n'importe quel modèle. Par
exemple, ce listener, qui ne fait pas partie du projet d'exemple :

```rust
use common::iam::shadows::UserShadow;
use laravel::event::{Event, listener};
use laravel::model::Updated;

#[listener]
pub async fn address_changed(event: Event<Updated<UserShadow>>) -> laravel::Result<()> {
    if event.changes.has(UserShadow::email) {
        tracing::info!(user_id = event.model.id, "the address of a user changed at iam");
    }

    Ok(())
}
```

## Remplir et réparer

Une copie ajoutée après coup est vide, et une écriture en masse chez le service qui possède les
données n'est pas annoncée. Les
mêmes commandes règlent les deux cas :

```shell
# The application keeping the copy requests the source rows.
./notifications shadows:want --sources=users
# Or the source owner announces the rows.
./iam shadows:announce users --keepers=notifications
```

## Une source sur son propre flux

Par défaut, une copie voyage sur le flux `default`, avec les autres événements. Une table qui change
beaucoup peut les retarder ; la copie se place alors sur un flux à part :
`#[shadow(service = "iam", source = "users", stream = "shadows", migrations = …)]`. Le propriétaire et
ceux qui gardent la copie lisent la même déclaration. Ce flux se déclare, dans le
[fichier de configuration](/fr/reference/configuration#le-fichier-de-configuration), chez `iam` et chez
ceux qui gardent la copie, par `archipelago.stream("shadows", Stream::driver("redis"))` ; ceux-ci
lancent un second consommateur :

```shell
./notifications stream:consume --stream=shadows
```

L'ordre n'existe qu'à l'intérieur d'un flux. Ici, `send_welcome` a besoin que la copie soit remplie
avant l'inscription : gardez les deux sur le même flux.

## Tester

Un test ne peut pas écrire la copie lui-même : elle refuse toute écriture sauf celle du paquet.
`shadow::announce` envoie l'annonce comme le ferait `iam`, et le paquet l'écrit dans la copie :

```rust
let ada: UserShadow = serde_json::from_value(json!({
    "id": 42,
    "name": "Ada",
    "email": "ada@example.com",
    "locale": "fr",
    "created_at": laravel::now().timestamp(),
    "updated_at": laravel::now().timestamp(),
}))?;
shadow::announce(ada).await?;
```

## Sur le fil

Un programme écrit dans un autre langage peut être le propriétaire d'une copie. Il annonce chaque
changement par un événement `archipelago.shadow.changed` sur le flux de la copie :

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
