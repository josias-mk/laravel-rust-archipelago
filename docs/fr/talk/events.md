# Publier et traiter des événements

Un événement annonce un fait qui s'est produit dans un service. Les autres services y réagissent à leur
rythme, sans que le service qui l'annonce sache qui écoute : ajouter un service qui réagit à une
inscription ne demande aucun changement chez `iam`. Pour demander quelque chose et attendre la réponse,
faites plutôt [un appel](/fr/talk/calls).

Le paquet fournit l'événement, que le service qui l'annonce publie dans `common` ; l'annonce,
`.emit()` ; la fonction qui le traite, marquée `#[stream_handler]` ; l'envoi gardé en base jusqu'à son
départ (`outbox`) ; et la commande qui lit les événements, `stream:consume`.

Dans cette page, `iam` annonce l'inscription d'Ada, et `notifications` lui envoie un mail de bienvenue :

```
iam                         flux                        notifications
 │                            │                               │
 │  une transaction :         │                               │
 │  écrit Ada,                │                               │
 │  annonce UserRegistered    │                               │
 │                            │                               │
 │  après la validation :     │                               │
 │  UserRegistered ──────────►│                               │
 │                            │  UserRegistered ─────────────►│  send_welcome
```

## Écrire l'événement

Un événement est une structure qui dérive `Event` et porte `#[event]`. Le service qui l'annonce la
publie dans `common`, pour que les autres puissent la lire.

| Option | Obligatoire | Rôle | Sans elle |
|---|---|---|---|
| `name` | oui | le nom de l'événement sur le flux | erreur de compilation |
| `version` | non | la version du contenu, à partir de 1 | `1` |
| `upcast` | non | la fonction qui convertit un contenu d'une version plus ancienne | aucune conversion |
| `stream` | non | le flux sur lequel il part | `default` |

```rust
use archipelago::stream::Event;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Event, Clone, Serialize, Deserialize)]
#[event(name = "iam.user.registered", version = 2, upcast = upcast)]
pub struct UserRegistered {
    pub user_id: i64,
}

// Version 1 named this field `id`.
fn upcast(from: u32, mut value: Value) -> Value {
    if from == 1
        && let Some(fields) = value.as_object_mut()
        && let Some(id) = fields.remove("id")
    {
        fields.insert("user_id".to_owned(), id);
    }

    value
}
```

`version` identifie le format du contenu de l'événement : les champs attendus et leur signification.
Ici, la version 1 utilise `id` et la version 2 utilise `user_id` ; les deux versions sont encodées en
JSON. La fonction `upcast` convertit l'ancien contenu avant le traitement
([faire évoluer un événement](#faire-evoluer-un-evenement)). `UserRegistered` ne porte que
l'identifiant de l'utilisateur. Pour préparer le mail de bienvenue, `send_welcome` lit le nom et
l'adresse dans la [copie des utilisateurs](/fr/talk/copies). Ces valeurs suivent les changements
annoncés par `iam`, au lieu de rester celles d'un ancien événement d'inscription.

Avec l'envoi `outbox`, choisi par défaut, l'action d'inscription écrit l'événement en base dans la
même transaction que l'utilisateur. Le publisher commence l'envoi après validation ; la commande de
reprise peut retrouver un événement non envoyé après un arrêt du processus
([ce que le paquet garantit](#ce-que-le-paquet-garantit)).

## Annoncer

`.emit().await?` annonce l'événement. Dans une transaction, il ne part qu'une fois la transaction
validée, et jamais si elle est annulée, comme un événement de Laravel Rust attend la validation avant
ses `#[listener]`. Hors d'une transaction, il part tout de suite : ce qui a été écrit avant `emit`
l'est déjà.

Chez `iam`, l'action d'inscription écrit Ada et annonce `UserRegistered` dans la même transaction :

```rust
use common::foundation::enums::Locale;
use common::iam::events::UserRegistered;
use laravel::context;
use laravel::db;
use laravel::model::create;
use archipelago::stream::Event;

use crate::http::handlers::auth::RegisterRequest;
use crate::models::User;

pub async fn register_user(request: &RegisterRequest) -> laravel::Result<User> {
    let name = request.name.as_str();
    let email = request.email.as_str();
    let password = request.password.as_str();
    // Set by set_locale when the request arrives.
    let locale = context::get::<Locale>("locale").unwrap_or_default();

    db::transaction(async |_tx| {
        let user = create!(User { name, email, password, locale }).await?;

        UserRegistered { user_id: user.id }.emit().await?;

        Ok(user)
    })
    .await
}
```

## Traiter

Un service traite un événement par une fonction asynchrone marquée `#[stream_handler]`. Son premier
paramètre est l'événement : la fonction est reliée à l'événement par ce type. Les paramètres suivants
demandent des services (`Inject<T>`) ou des réglages (`Section<T>`), comme un `#[listener]` de Laravel
Rust. Elle rend `laravel::Result<()>`.

| Option | Rôle | Sans elle |
|---|---|---|
| `name` | le nom sous lequel le paquet garde ses réussites et ses échecs | le chemin de la fonction, comme `app::handlers::send_welcome::send_welcome` |
| `interceptors` | les intercepteurs ajoutés à cette seule fonction, comme `HandleOnce` | seulement ceux de tout le service |
| `tries`, `backoff`, `on_failure` | les essais, les attentes entre eux, la conduite après le dernier échec | ceux du flux, puis ceux du service ([un handler qui échoue](/fr/talk/events#un-handler-qui-echoue)) |

Les fonctions de la bibliothèque `app` du service sont trouvées toutes seules ; une autre bibliothèque
ajoute les siennes avec `config.section_mut::<Archipelago>().discover(env!("CARGO_CRATE_NAME"))` dans
la fonction `config` de son fournisseur.

Chez `notifications`, `send_welcome` lit Ada dans sa [copie des utilisateurs](/fr/talk/copies) et lui
envoie le mail de bienvenue. `HandleOnce` écarte une seconde livraison du même événement
([ce que le paquet garantit](#ce-que-le-paquet-garantit)) :

```rust
use common::iam::events::UserRegistered;
use common::iam::shadows::UserShadow;
use laravel::model::create;
use laravel::{db, mail};
use archipelago::stream::{HandleOnce, stream_handler};

use crate::mail::Welcome;
use crate::models::{Notification, NotificationType};

// The table allows another row for Ada; HandleOnce filters repeated deliveries.
#[stream_handler(interceptors = [HandleOnce])]
pub async fn send_welcome(event: UserRegistered) -> laravel::Result<()> {
    let user = UserShadow::find_or_fail(event.user_id).await?;

    // The row and the queued mail commit together.
    db::transaction(async |_tx| {
        create!(Notification {
            user_id: user.id,
            r#type: NotificationType::Welcome,
        })
        .await?;

        // The queued mail is released only after the transaction commits.
        mail::to(&user.email)
            .queue(Welcome { name: user.name.clone(), locale: user.locale })
            .await?;

        Ok(())
    })
    .await
}
```

## Les processus à faire tourner

Comme `queue:work` pour les jobs, chaque service fait tourner des commandes longues, sous un
gestionnaire de processus :

| Commande | Quand | Rôle |
|---|---|---|
| `stream:publish` | envoi `outbox` | reprend les publications après expiration de leur réservation |
| `stream:consume` | si le service lit des événements | les remet à ses handlers ; `--stream=shadows` pour un autre flux que `default`, dans un processus à part |

```shell
# Development.
laravel stream:consume
# Production, using the service binary.
./analytics stream:consume
```

Avec Redis Streams, le transport utilise un groupe de lecture pour `analytics` et un autre pour
`notifications`. Le consommateur d'`analytics` reprend à la position de son groupe après un arrêt,
sans modifier celle de `notifications`. Plusieurs processus d'`analytics` se partagent les événements
du même groupe. Pour conserver l'ordre entre ces processus, le réglage de
[lecteur unique](/fr/reference/stream-redis#un-ou-plusieurs-lecteurs) réserve la lecture à un seul
processus à la fois.

Avec l'envoi `outbox`, le publisher du processus d'inscription tente l'envoi après validation de la
transaction. Si ce processus s'arrête avant l'envoi, l'événement reste en base avec une réservation
qui expire. `stream:publish` reprend les publications dont la réservation a expiré. Sans cette
commande, ces publications restent affichées comme non envoyées par `stream:monitor`.
Un arrêt demandé par Ctrl+C permet aux commandes de terminer le travail en cours, comme `queue:work`
termine le job en cours.

## Ce que le paquet garantit

**L'envoi commence après validation de la transaction.** Le publisher prend en charge les événements
émis par l'action d'inscription. Le réglage `EVENT_STREAM_PUBLISHER_DRIVER` choisit ce composant :
`outbox` conserve l'événement en base avant l'envoi ; `direct` prépare l'envoi en mémoire. Si la
transaction est annulée, aucun des deux publishers n'envoie l'événement.

**`outbox` (défaut)** conserve l'événement dans la même transaction que l'utilisateur : c'est le
principe de la boîte d'envoi transactionnelle. `emit()` ajoute la ligne à `event_stream_publications`.
Après validation, le publisher du processus qui a reçu l'inscription tente l'envoi au transport.
La ligne contient l'événement et la réservation de ce processus, avec une date d'expiration.
Le publisher renouvelle cette réservation pendant ses tentatives. Après un arrêt du processus et
l'expiration de la réservation, `stream:publish` reprend l'envoi.

```
iam                        base d'iam                     transport             stream:publish
 │                             │                              │                        │
 │  transaction :              │                              │                        │
 │  Ada + ligne d'outbox ─────►│  ligne tenue par iam         │                        │
 │                             │                              │                        │
 │  après le commit :          │                              │                        │
 │  envoie Ada ──────────────────────────────────────────────►│                        │
 │                             │                              │                        │
 │  envoi réussi :             │                              │                        │
 │  retire la ligne ──────────►│                              │                        │
 │                             │                              │                        │
 │  envoi raté : iam garde la ligne, réessaie et prolonge sa tenue                     │
 │                             │                              │                        │
 ✗  iam s'arrête :             │  la tenue expire             │                        │
                               │                              │                        │
                               │◄─────────────────────────────│── prend la ligne ──────┤
                               │                              │◄───── envoie Ada ──────┤
```

Le publisher tente donc l'envoi après validation, sans attendre la commande de reprise. Plusieurs
processus `stream:publish` peuvent tourner sur plusieurs machines : une réservation désigne le
processus autorisé à reprendre chaque flux. Le réglage `EVENT_STREAM_PUBLISHER_OUTBOX_RELAY_DRIVER`
choisit le stockage de cette réservation : la table `event_stream_publication_relays` avec `database`
par défaut, ou Redis avec `redis`. `EVENT_STREAM_PUBLISHER_OUTBOX_TIMEOUT` fixe l'attente de la
réponse du transport pour un lot, à 30 s par défaut. Sans réponse dans ce délai, le publisher conserve
les événements non confirmés pour une nouvelle tentative.

L'ordre d'un flux est gardé dans un même processus : un événement raté retient ceux que ce processus a
émis après lui. Deux processus qui émettent dans le même flux envoient chacun le leur.

`outbox`, sa commande et ses tables viennent de la bibliothèque
`laravel-archipelago-stream-publisher-outbox` : le service ajoute
[son fournisseur](/fr/getting-started/installation), et `migrate` crée ses tables. Le fournisseur
déclare lui-même ses migrations, depuis la bibliothèque, quand `EVENT_STREAM_PUBLISHER_DRIVER` vaut
`outbox` : il n'y a aucun fichier à copier dans le service.

Si `stream:publish` ne tourne pas, ce qu'un processus mort a laissé ne part pas : `stream:monitor`
l'affiche dans les publications en attente. Si un processus s'arrête entre l'envoi et la mise à jour de
la ligne, l'événement repart une seconde fois avec le même `id` dans son enveloppe : un handler avec
l'intercepteur `HandleOnce` l'ignore, les autres doivent supporter de le recevoir deux fois.

**`direct`** envoie l'événement juste après le commit, sans outbox, comme laravel-streamer. Il ne
demande ni table, ni `stream:publish`. Mais si le processus s'arrête ou si le transport ne répond pas
entre le commit et l'envoi, l'événement est perdu : Laravel Rust garde ses rappels après commit en
mémoire.

Un autre publisher se branche par une bibliothèque : voir [écrire un pilote](/fr/extend/driver).

L'outbox ne garde que ce qui n'est pas encore parti : rien à nettoyer. Le paquet ne
planifie [aucune commande](/fr/talk/events#planifier).

**Mémoriser les traitements réussis.** Le flux peut livrer deux fois le même événement après un arrêt.
Le consumer est le composant qui reçoit les événements et lance les handlers.
`EVENT_STREAM_CONSUMER_DRIVER` choisit la réception `direct` par défaut, ou `inbox` avec stockage en
base. Ces consumers mémorisent la réussite à des moments différents :

- **`direct`**, avec l'intercepteur `#[stream_handler(interceptors = [HandleOnce])]`, demande au
  transport si le handler a déjà réussi pour cet événement. Sans réussite enregistrée, l'intercepteur
  laisse le handler s'exécuter puis demande au transport de mémoriser le résultat. `EVENT_STREAM_CONSUMER_HANDLED_KEEP_TIME` fixe la
  durée de conservation, à 7 jours par défaut. Avec Redis, la réussite est stockée sous la clé
  `stream:{stream}:{service}:consumptions:{event_id}:{handler}`.
- **`inbox`** écrit une ligne par événement et par handler à l'arrivée. Le consumer valide les
  écritures du handler et l'état « traité » dans la même transaction. Une nouvelle livraison retrouve
  la ligne déjà traitée, sans exiger l'intercepteur `HandleOnce`.

Le paquet enregistre chaque réussite et chaque échec sous le nom du handler : par défaut, le chemin de
la fonction, comme `app::handlers::send_welcome::send_welcome`. Déplacer ou renommer la fonction change
ce nom. `#[stream_handler(name = "notifications.send_welcome")]` donne un nom qui ne change pas.

```
consumer direct                    send_welcome                    transport Redis
      │                                  │                                │
      │  pull ───────────────────────────────────────────────────────────►│
      │◄──────────────────────────────────────────── UserRegistered(Ada) ─┤
      │  déjà traité ? ──────────────────────────────────────────────────►│
      │◄─────────────────────────────────────────────────────────── non ──┤
      │  send_welcome(Ada) ─────────────►│                                │
      │◄──────────── mail mis en file ───┤                                │
      │  retiens « traité » 7 jours ─────────────────────────────────────►│
      │  acknowledge ────────────────────────────────────────────────────►│
      │                                  │                                │
      │  Ada est livrée une seconde fois :                                │
      │  déjà traité ? ──────────────────────────────────────────────────►│
      │◄──────────────────────────── oui : send_welcome n'est pas lancé ──┤
```

C'est le cas de [`send_welcome`](#traiter) de `notifications` :
sa table `notifications` accepte une seconde ligne pour Ada, et une seconde livraison enverrait un second
mail. Avec la marque, la seconde livraison est écartée.

Avec `direct`, la réussite est gardée juste après le handler, hors de sa transaction : un arrêt entre
la fin du handler et cette écriture laisse le handler repartir à la livraison suivante. Un handler sans
la marque doit supporter de recevoir deux fois le même événement.

**Un handler qui échoue** bloque le flux, abandonne l'événement ou le met de côté pour le relancer
seul, [selon votre choix](/fr/talk/events#un-handler-qui-echoue).

**L'ordre est celui des envois.** Les événements d'une même transaction partent dans l'ordre où ils
ont été émis. Entre deux demandes simultanées, rien n'est garanti.

## Les intercepteurs

Un intercepteur implémente `StreamInterceptor` et ajoute un contrôle ou une mesure autour d'une étape.
Les quatre méthodes ci-dessous correspondent à l'émission,
à la publication, à la réception et à chaque essai d'un handler. `next.run()` exécute l'étape entourée :
le code de l'intercepteur peut agir avant et après cet appel.

```
iam                         flux                        notifications
 │                            │                               │
 │  emitting : début          │                               │
 │    emit(UserRegistered)    │                               │
 │  emitting : fin            │                               │
 │                            │                               │
 │  publishing : début        │                               │
 │    le lot ────────────────►│                               │
 │  publishing : fin          │                               │
 │                            │                               │  receiving : début
 │                            │  UserRegistered ─────────────►│
 │                            │                               │    handling : début
 │                            │                               │      send_welcome
 │                            │                               │    handling : fin
 │                            │◄──────────── acknowledge ─────┤
 │                            │                               │  receiving : fin
```

| Méthode | Chez qui | Autour de |
|---|---|---|
| `emitting` | l'émetteur, dans sa requête | `emit()` ; l'enveloppe peut changer avant de continuer |
| `publishing` | l'émetteur | l'envoi d'un lot au transport |
| `receiving` | le récepteur | un événement, du `pull` à sa confirmation |
| `handling` | le récepteur | chaque essai de chaque handler |

Chaque intercepteur a un début, avant `next.run()`, et une fin, après. Le schéma ci-dessus montre la
réception `direct`, où `handling` tourne à l'intérieur de `receiving`. Avec `inbox`, l'événement est
confirmé dès que sa ligne par handler est écrite, et `send_welcome` tourne après la fin de `receiving` :

```
avec direct :
    flux                    consumer direct
      │                            │
      │  UserRegistered ──────────►│  receiving : début
      │                            │    handling : début
      │                            │      send_welcome
      │                            │    handling : fin
      │◄────────── acknowledge ────┤
      │                            │  receiving : fin

avec inbox :
    flux                    consumer inbox                base de notifications
      │                            │                               │
      │  UserRegistered ──────────►│  receiving : début            │
      │                            │  une ligne par handler ──────►│
      │◄────────── acknowledge ────┤                               │
      │                            │  receiving : fin              │
      │                            │                               │
      │                            │  handling : début             │
      │                            │    send_welcome               │
      │                            │  handling : fin               │
```

Par exemple, cet intercepteur `Timing`, qui ne fait pas partie du projet d'exemple, journalise la
durée de chaque traitement :

```rust
use std::time::Instant;

use archipelago::stream::{Envelope, HandleNext, StreamInterceptor};

pub struct Timing;

impl StreamInterceptor for Timing {
    async fn handling(&self, envelope: &Envelope, handler: &str, next: HandleNext<'_>) -> laravel::Result<()> {
        let started = Instant::now();
        let handled = next.run().await;
        tracing::info!(
            event = envelope.name.as_str(),
            handler,
            milliseconds = started.elapsed().as_millis() as u64,
            failed = handled.is_err(),
            "event handled"
        );

        handled
    }
}
```

Pour tout le service, avec les intercepteurs des appels :

```rust
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use archipelago::{ArchipelagoServiceProvider, WithInterceptors};

use crate::interceptors::Timing;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
        })
        .with_interceptors(|interceptors| {
            interceptors.stream(|stream| {
                stream.append(Timing);
            });
        })
}
```

Pour mesurer seulement `send_welcome`, la fonction porte la marque
`#[stream_handler(interceptors = [Timing])]`. Les intercepteurs globaux entourent les intercepteurs
déclarés sur la fonction. Si un essai échoue, l'interception `handling` est exécutée de nouveau à
l'essai suivant. Les intercepteurs tournent aussi avec
[le fake des tests](/fr/talk/events#tester) : `emitting` et `publishing` à l'émission, `receiving` et
`handling` avec `stream::receive`.

## Traiter en tâche de fond

Un handler qui a un travail long le met dans une file de Laravel Rust, dans sa transaction : la mise
en file est validée avec elle, puis un processus `queue:work` fait le travail. Dans l'exemple,
`send_welcome` met ainsi son mail en file ([son code](#traiter)).

La réussite de `send_welcome` signifie que le mail a été mis en file, pas que le destinataire a reçu
le mail. Après la mise en file, les erreurs d'envoi suivent les règles de la file Laravel Rust.
Les essais du handler et son intercepteur `HandleOnce` concernent la préparation et la mise en file,
pas l'exécution ultérieure du mail.

## Tester

`stream::fake()` remplace l'envoi des événements par un stockage en mémoire, sans Redis. Après la
validation de la transaction, le test vérifie ce qui a été émis ; une transaction annulée n'ajoute
rien.

```rust
let streams = stream::fake().await;

app.post("/api/v1/register")
    .json(json!({ "name": "Ada", "email": "ada@example.com", "password": "correct-horse" }))
    .await
    .assert_created();

streams.assert_emitted_where::<UserRegistered>(|event| event.user_id > 0);
```

`assert_emitted`, `assert_emitted_where` et `assert_emitted_times` vérifient la présence d'un
événement et son nombre d'émissions ; `assert_not_emitted`, `assert_not_emitted_where` et
`assert_nothing_emitted` vérifient les absences. `emitted::<UserRegistered>()` rend les événements
enregistrés, reconstruits depuis leur contenu JSON.

`stream::receive` livre un événement aux handlers du service, comme le ferait `stream:consume`. Livré
deux fois, `UserRegistered` ne crée qu'une notification chez `notifications`, grâce à `HandleOnce` :

```rust
let envelope = stream::envelope(&UserRegistered { user_id: 42 })?;

stream::receive(&envelope).await?;
stream::receive(&envelope).await?;

assert_eq!(Notification::query().count().await?, 1);
```

Les intercepteurs tournent aussi dans le faux : `emitting` et `publishing` à l'émission, `receiving` et
`handling` avec `stream::receive`.

## Faire évoluer un événement

Quand le service qui annonce un événement renomme un champ, le flux contient encore les événements publiés avec
l'ancien nom. Le numéro de version permet au code de réception de distinguer les deux contenus
avant de lancer les fonctions de traitement.

- **Vous ajoutez un champ facultatif.** Tout le monde sait encore lire l'événement : la version ne
  change pas.
- **Vous renommez un champ, le retirez ou changez son sens.** Un service déjà déployé ne sait plus le
  lire : passez à la version suivante et écrivez comment convertir l'ancien contenu.

Ici la version 2 renomme `id` en `user_id` :

```rust
use archipelago::stream::Event;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Event, Clone, Serialize, Deserialize)]
#[event(name = "iam.user.registered", version = 2, upcast = upcast)]
pub struct UserRegistered {
    pub user_id: i64,
}

// Version 1 named this field `id`.
fn upcast(from: u32, mut value: Value) -> Value {
    if from == 1
        && let Some(fields) = value.as_object_mut()
        && let Some(id) = fields.remove("id")
    {
        fields.insert("user_id".to_owned(), id);
    }

    value
}
```

Vos fonctions de traitement reçoivent le contenu converti vers leur version. Déployez les services qui écoutent avant `iam` :
un service qui reçoit une version plus récente que la sienne ne traite rien, et l'événement attend
son déploiement.

## Choisir les destinataires

Par défaut, tout service qui a une fonction pour l'événement le traite. La méthode `emit_to` permet
de fournir une liste de noms de services destinataires. Seules les fonctions de ces services
reçoivent l'événement. Dans ce projet, `UserRegistered` est traité par `notifications` ; `analytics`
utilise les annonces de copie des utilisateurs pour ses statistiques d'inscriptions.

## La trace d'une demande

La trace d'une demande suit ses appels et ses événements jusqu'aux autres services quand Laravel Rust
trace, c'est-à-dire quand son option `opentelemetry` est active et qu'une adresse d'envoi est réglée
([traces de Laravel Rust](https://github.com/laravel/rust-framework/blob/0.x/docs/tracing.md)). Le
paquet n'a pas d'option à activer et rien à écrire dans les services :

- pour un appel, le client HTTP de Laravel Rust envoie `traceparent` en en-tête HTTP, et `rpc:serve`
  le reprend ;
- pour un événement, le paquet met `traceparent` dans les en-têtes de l'enveloppe au moment de
  l'annonce, et le reprend avant chaque essai d'une fonction de traitement.

L'inscription d'Ada chez `iam` et l'envoi de son mail de bienvenue par `notifications` apparaissent
ainsi dans une seule trace de votre outil de suivi. Le format est celui de W3C Trace Context, que
Laravel Rust utilise lui-même.

Le format d'un événement sur le réseau est dans
[Autres langages](/fr/reference/stream-redis#l-enveloppe-d-un-evenement).

## Transmettre le contexte

Le contexte Laravel d'une requête ne suit pas l'événement : le handler s'exécute dans le contexte du
service qui reçoit.

Par exemple, pendant l'inscription d'Ada, le middleware `set_locale` d'`iam` range sa langue dans le contexte
Laravel : `context::add("locale", "fr")`. Chaque ligne de journal d'`iam` porte alors `locale=fr`.
Quand `notifications` traite `iam.user.registered`, son contexte ne contient pas cette langue : le
traitement s'exécute dans le contexte de `notifications`, pas dans celui de la requête d'`iam`.

L'intercepteur `stream::PropagateContext`, fourni par le paquet, fait ce que Laravel fait pour un job
mis en file : l'événement emporte les valeurs du contexte de celui qui l'annonce. À l'annonce,
`PropagateContext` ajoute chaque valeur écrite avec `context::add` aux en-têtes de l'enveloppe, sous la
clé `context.<nom>`. Avant chaque essai d'une fonction de traitement, il range ces valeurs dans le
contexte du service qui reçoit.

```
iam                                    notifications
 │                                           │
 │  context::add("locale", "fr")             │
 │                                           │
 │  PropagateContext, à l'annonce :          │
 │  en-tête context.locale = "fr"            │
 │                                           │
 │  UserRegistered { user_id: 42 } ─────────►│
 │                                           │  PropagateContext, avant send_welcome :
 │                                           │  context::add("locale", "fr")
 │                                           │
 │                                           │  send_welcome lit "fr" ;
 │                                           │  les journaux portent locale=fr
```

Les valeurs écrites avec `context::add_hidden` restent dans le service. `PropagateContext` n'est pas
actif par défaut : activez-le pour tout le service, chez celui qui annonce comme chez celui qui
reçoit.

```rust
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use archipelago::stream::PropagateContext;
use archipelago::{ArchipelagoServiceProvider, WithInterceptors};

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
        })
        .with_interceptors(|interceptors| {
            interceptors.stream(|stream| {
                stream.append(PropagateContext);
            });
        })
}
```

Pour les appels, l'intercepteur `rpc::PropagateContext` fait la même chose
([transmettre le contexte d'un appel](/fr/talk/calls#transmettre-le-contexte)).

## Planifier

Le paquet n'enregistre aucune tâche de nettoyage dans la planification. Ajoutez les tâches nécessaires
pour les lignes de réception déjà traitées, les échecs conservés et les anciens événements du flux :

```rust
use laravel::schedule::{self, Schedule};

#[schedule::tasks]
fn stream_maintenance(schedule: &mut Schedule) {
    // When EVENT_STREAM_CONSUMER_DRIVER=inbox.
    schedule.command("stream:prune-consumptions --until=7d").daily();
    // For handlers using defer.
    schedule.command("stream:flush-failures --until=7d").daily();
    // iam is the only emitter on the default stream; seven days stay for stream:replay.
    schedule.command("stream:prune --until=7d").daily();
}
```

| Commande | Ce qu'elle évite |
|---|---|
| `stream:prune-consumptions --until=7d` | une inbox sans fin |
| `stream:flush-failures --until=7d` | des échecs gardés sans fin |
| `stream:prune --until=7d` | un flux qui remplit la mémoire de Redis |

L'outbox ne demande aucune commande de nettoyage : le publisher supprime les lignes dont l'envoi est confirmé.
`stream:prune-consumptions --until=7d` garde les lignes traitées depuis moins de 7 jours : un
événement relu après l'effacement de sa ligne serait traité de nouveau. Sans `--until`, la commande
efface toutes les lignes traitées. Avec `direct`, les réussites de `HandleOnce` gardées par le
transport expirent d'elles-mêmes après `EVENT_STREAM_CONSUMER_HANDLED_KEEP_TIME` (7 jours).
`stream:prune` ne retire que ce que tous les services qui lisent le flux ont confirmé, et rien
après `--until` (la date de la tâche, relue à chaque passage) : `--until=7d` garde
7 jours, ce que `stream:replay` peut relire. Le flux est commun aux trois services : une seule tâche
suffit, et elle tourne dans `iam`, le seul service qui écrit sur le flux `default`.

Redis ne connaît un service qu'à son premier `stream:consume`, et un nouveau service lit le flux
depuis son début : démarré dans les 7 jours, il ne perd rien de ce que le flux garde. Pour un service
déployé mais pas encore démarré, `--services=<nom>` empêche `stream:prune` de retirer quoi que ce soit
tant que ce service n'a jamais lu le flux.

Un service ajouté plus tard qui ne veut pas des anciens événements démarre avec
`EVENT_STREAM_CONSUMER_START=new` : un `notifications` ajouté au cinquième jour n'envoie alors pas de
mail de bienvenue aux inscriptions déjà dans le flux, seulement aux suivantes. Ce service n'a rien à
protéger, et `--services` est inutile pour lui. Le réglage ne compte qu'au premier `stream:consume` :
ensuite, le service reprend à sa propre position. Un flux déclaré avec `.start(…)` le remplace pour
ce flux : `notifications` peut lire `default` en `Start::New` et `shadows` en `Start::All`
([déclarer un flux](/fr/reference/configuration)).

## Vider le flux

`stream:clear` retire tous les événements du flux, traités ou non, comme `queue:clear` le fait pour
une file de jobs : par exemple un flux rempli d'événements mal formés pendant le développement. En
production, la commande demande une confirmation ; `--force` la lance sans la demander. Chaque service
garde sa position et reprend au premier événement écrit après. Les échecs gardés pour une relance
restent : chacun garde le message entier.

```shell
./iam stream:clear
./iam stream:clear --stream=shadows --force
```

## Un handler qui échoue

Quand un handler échoue, le consumer le réessaie selon trois options : `tries` fixe le nombre
d'essais, `backoff` les attentes entre les essais, `on_failure` la conduite après le dernier échec.
Le consumer prend les options du handler, puis celles du flux pour les options absentes, puis les
réglages de l'application.

Dans l'exemple ci-dessous, le consumer réessaie `send_welcome` jusqu'à trois fois. Après le troisième
échec, la règle `defer` conserve l'échec pour une relance et permet le traitement des événements
suivants :

```rust
use common::iam::events::UserRegistered;
use common::iam::shadows::UserShadow;
use laravel::model::create;
use laravel::{db, mail};
use laravel::time::ToSpan;
use archipelago::stream::{HandleOnce, stream_handler};

use crate::mail::Welcome;
use crate::models::{Notification, NotificationType};

// The table allows another row for Ada; HandleOnce filters repeated deliveries.
#[stream_handler(tries = 3, backoff = [10.seconds(), 1.minutes()], on_failure = defer, interceptors = [HandleOnce])]
pub async fn send_welcome(event: UserRegistered) -> laravel::Result<()> {
    let user = UserShadow::find_or_fail(event.user_id).await?;

    // The row and the queued mail commit together.
    db::transaction(async |_tx| {
        create!(Notification {
            user_id: user.id,
            r#type: NotificationType::Welcome,
        })
        .await?;

        // The queued mail is released only after the transaction commits.
        mail::to(&user.email)
            .queue(Welcome { name: user.name.clone(), locale: user.locale })
            .await?;

        Ok(())
    })
    .await
}
```

| Règle | Ce qui arrive au handler | Les événements suivants |
|---|---|---|
| `block` (défaut) | retenté jusqu'à réussir, `tries` ne compte pas | attendent |
| `skip` | abandonné pour cet événement | passent |
| `defer` | son échec est gardé pour une relance | passent |

Prenez `block` quand l'ordre compte, ou quand un service pas encore redéployé doit attendre un
événement qu'il ne sait pas encore lire. Si le service tourne en plusieurs processus, ou peut
redémarrer pendant qu'un événement bloque, ajoutez `EVENT_STREAM_CONSUMER_SINGLE_ACTIVE=true` : sans lui,
l'ordre n'est pas garanti entre les processus. Les autres handlers de l'événement, déjà passés, ne
sont pas relancés : seul celui qui échoue est retenté. `stream:monitor` affiche combien de fois
l'événement bloquant a été remis au service.

Le renouvellement de la réservation dépend du consumer :

```
avec direct :
 consumer direct                transport Redis
       │                               │
       │  renew(événement d'Ada) ─────►│
       │◄─────── réservation prolongée ┤

avec inbox :
 consumer inbox                 base de notifications
       │                               │
       │  prolonge la réservation ────►│
       │  de la ligne                  │
       │                               │
       │  valide ensemble les ────────►│
       │  écritures du handler         │
       │  et l'état « traité »         │
```

Avec `direct`, le consumer demande au transport de renouveler la réservation pendant le traitement et
les attentes entre essais. `EVENT_STREAM_CONSUMER_HEARTBEAT_TIME` fixe l'intervalle de renouvellement,
à 20 s par défaut. `EVENT_STREAM_CONSUMER_TAKEOVER_TIME` fixe le délai avant reprise par un autre
processus, à 60 s par défaut. Après des échecs de renouvellement pendant la différence entre ces deux
durées, le consumer abandonne l'exécution en cours.

Avec `inbox`, le consumer renouvelle la réservation de la ligne en base pendant le traitement.
Avant de valider la transaction, le consumer vérifie que la réservation appartient encore à cette
exécution. Si un autre processus a repris la ligne, les écritures de cette transaction sont annulées.

### Avec `defer`

Quand un handler épuise ses essais avec `defer`, le consumer `direct` construit un enregistrement
contenant l'événement, le nom du handler et les informations sur l'erreur.
Le consumer appelle `record_failure`, la méthode du transport chargée de conserver cet échec.
Le transport Redis est le code qui écrit ces données dans le serveur Redis ; le transport ne
décide pas si le handler a échoué.

```
consumer direct                    send_welcome                    transport Redis
      │                                  │                                │
      │  send_welcome(Ada) ─────────────►│                                │
      │◄─────────────────────── erreur ──┤                                │
      │                                  │                                │
      │  réessaie selon tries et backoff │                                │
      │                                  │                                │
      │  garde l'échec ──────────────────────────────────────────────────►│
      │◄──────────────────────────────────────────────────── échec gardé ─┤
      │  acknowledge ────────────────────────────────────────────────────►│
```

Le consumer confirme la réception après le stockage de l'échec. Si ce stockage échoue, le consumer
ne confirme pas l'événement : le travail à reprendre n'est pas abandonné.

Si plusieurs handlers du service lisent cet événement, seul celui qui a échoué est gardé, et lui seul
sera relancé. Un échec par événement et par handler : livré de nouveau et en échec une seconde fois,
le même handler ajoute un échec au premier au lieu d'en créer un autre. L'échec garde le message
entier : `stream:prune` peut retirer l'événement du flux sans que la relance le perde. Avec le consumer
`inbox`, les échecs sont des lignes de sa table.

```shell
# List notifications failures, newest first.
./notifications stream:list-failures
# Retry all failures or filter by event ID, event name and handler.
./notifications stream:retry-failures all
./notifications stream:retry-failures <identifiant de l'événement>
./notifications stream:retry-failures all --event=iam.user.registered --handler=send_welcome
```

```
stream:retry-failures       stream:consume          send_welcome          transport Redis
        │                          │                      │                      │
        │  relance l'échec d'Ada ───────────────────────────────────────────────►│
        │                          │                      │                      │  retire l'échec
        │                          │                      │                      │  de la liste
        │                          │  pull ─────────────────────────────────────►│
        │                          │◄──── UserRegistered, pour send_welcome seul ┤
        │                          │  send_welcome ──────►│                      │
        │                          │  acknowledge ──────────────────────────────►│
```

Avec `direct` et Redis, le transport copie l'événement dans le flux de relance de `notifications`, puis
retire la fiche d'échec. Le consumer de `notifications` lit ce flux et rappelle seulement `send_welcome`.
Les consumers des autres applications ne lisent pas ce flux de relance.

Avec `inbox`, la commande remet la ligne du traitement en attente dans la base de `notifications`. Le
consumer reprend cette ligne et lance le handler associé. Dans les deux cas, un nouvel échec remet
le traitement dans la liste avec un échec supplémentaire ; une réussite termine le traitement.
Deux commandes de relance simultanées ne remettent le même échec en attente qu'une fois. Si le handler
a été renommé, la commande signale le nom introuvable et conserve l'échec.

Si l'échec ne peut pas être gardé, par exemple quand Redis ne répond pas, l'événement n'est pas
confirmé : il revient, comme avec `block`, jusqu'à ce que l'échec soit gardé.

`defer` ne garde pas l'ordre. Un événement relancé après de plus récents peut écraser une valeur.

### Débloquer un service

Avec `block`, un handler qui échoue toujours retient le flux. Pour débloquer le service avant d'avoir
corrigé :

```shell
# Skip the oldest failed event for this service.
./notifications stream:skip
# Skip all events up to a date, including unread events.
./notifications stream:skip --until="2026-12-02 12:00"
```

## Relire d'anciens événements

```shell
./notifications stream:replay --since="2026-12-02 09:00" --until="2026-12-02 10:00" --where=name=iam.user.registered
```

La commande lit une tranche du flux et la donne aux handlers du service. La position du service ne
bouge pas et les nouveaux événements continuent d'être traités. Un handler avec l'intercepteur
`HandleOnce` ignore ce qu'il a déjà traité ; les autres sont exécutés de nouveau, et doivent le supporter.

## Voir où en est le service

```shell
# Show lag, failures and pending publications.
./notifications stream:monitor
# Forget one failure without retrying, or failures older than two days.
./notifications stream:forget-failure <identifiant de l'événement>
./notifications stream:flush-failures --until=2d
```

Un service retiré garde sa position, et `stream:prune` conserve tout ce qu'il n'a pas lu. Supprimez
son groupe dans chaque flux qu'il lisait, `{stream}` étant le nom du flux :

```shell
redis-cli -n 5 XGROUP DESTROY stream:{stream} analytics
```

## Archiver

```shell
./iam stream:export archives/events.jsonl --until="2026-12-01 00:00" --acknowledged --prune
./iam stream:import archives/events.jsonl
```

L'export copie le contenu du flux, une enveloppe par ligne, sur le disque de Laravel Rust que nomme
`EVENT_STREAM_ARCHIVE_DISK` (le disque par défaut quand il est vide). `--acknowledged` ne garde que ce
que tous les services qui lisent le flux ont confirmé ; avec `--until`, l'export s'arrête à la plus
ancienne des deux limites. `--prune` retire ensuite du flux exactement ce que l'export a lu : lancées
l'une après l'autre, `stream:export` puis `stream:prune` calculeraient chacune sa limite, et un
événement confirmé entre les deux serait retiré sans être archivé. L'import remet une archive dans ses flux, avec les mêmes
identifiants : tous les services la reçoivent de nouveau. Une archive ne garde pas les positions du
flux : à l'import, `--since` et `--until` prennent des dates. Pour qu'un seul service relise, prenez
`stream:replay`.
