# Brancher un service

À la fin de cette page, `analytics` charge le paquet, sait joindre `iam` et partage le flux avec les
autres services.

Dans cet exemple, `analytics` reste une application Laravel Rust ordinaire. Ajoutez le paquet, les
transports HTTP et Redis et l'envoi avec stockage. Configurez ensuite le nom `analytics`, l'adresse
d'`iam` et le Redis partagé pour les événements et les réponses conservées.

## Les dépendances

```toml
# services/analytics/Cargo.toml, under [dependencies]
laravel-archipelago = { version = "0.3", features = ["database", "distributed-cache"] }
laravel-archipelago-rpc-http = "0.3"
laravel-archipelago-stream-transport-redis = "0.3"
laravel-archipelago-stream-publisher-outbox = "0.3"
common = { path = "../../common" }
```

## Les fournisseurs

`analytics` active l'option `database` du cœur parce que `keep::<UserShadow>()` garde la copie des
utilisateurs dans la base d'`analytics`. L'outbox active aussi cette option pour sa propre table. Une
passerelle qui ne fait que des appels HTTP à `iam` utilise le cœur et `rpc-http` sans cette option ni
moteur de base de données Laravel Rust.

Un fournisseur active une bibliothèque dans l'application : ses réglages, ses commandes et les
composants nécessaires à son fonctionnement. `analytics` enregistre les fournisseurs du paquet, des
transports et du code commun :

```rust
// services/analytics/src/app.rs, providers
use common::foundation::FoundationServiceProvider;
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use archipelago::ArchipelagoServiceProvider;
use archipelago_rpc_http::RpcHttpServiceProvider;
use archipelago_stream_publisher_outbox::OutboxPublisherServiceProvider;
use archipelago_stream_transport_redis::RedisStreamServiceProvider;

use crate::config::archipelago::archipelago;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
            providers.add(RpcHttpServiceProvider);
            providers.add(RedisStreamServiceProvider);
            providers.add(OutboxPublisherServiceProvider);
            providers.add(FoundationServiceProvider);
        })
        .with_config(archipelago)
}
```

`FoundationServiceProvider`, défini dans [`common`](/fr/talk/common#ce-que-foundation-ajoute), active
les réglages de la passerelle, la vérification d'identité et la détection de la langue du visiteur.

`OutboxPublisherServiceProvider` active l'envoi avec stockage avant publication, le choix par défaut.
Le fournisseur déclare la table des événements à envoyer et, avec
`EVENT_STREAM_PUBLISHER_OUTBOX_RELAY_DRIVER=database`, la table qui réserve chaque flux à un processus
de reprise. Ce réglage choisit le stockage des réservations ; `database` est sa valeur par défaut.
La commande `migrate` crée ces tables à partir des migrations fournies par la bibliothèque.

Un service qui envoie avec `EVENT_STREAM_PUBLISHER_DRIVER=direct` n'ajoute pas la bibliothèque, et
n'a pas ces tables.

## La configuration

Le fournisseur lit les valeurs simples, comme le nom de l'application et le secret partagé, dans le
[`.env`](#l-environnement). Le fichier de configuration déclare l'adresse d'`iam` pour les appels HTTP
et la copie des utilisateurs à conserver. `with_config(archipelago)` demande à Laravel Rust d'exécuter
cette déclaration pendant la configuration de l'application :

```rust
// services/analytics/src/config/archipelago.rs
use common::foundation::enums::Service;
use common::iam::shadows::UserShadow;
use laravel::config::{Config, Env};
use archipelago::config::Archipelago;
use archipelago_rpc_http::config::RpcHttp;

pub fn archipelago(config: &mut Config, env: &Env) {
    // The HTTP driver configures the addresses analytics calls.
    config
        .section_mut::<RpcHttp>()
        .service(Service::Iam.name(), env.require::<String>("IAM_HOST"));
    // The authenticated request user is read from this copy.
    config.section_mut::<Archipelago>().keep::<UserShadow>();
}
```

```rust
// services/analytics/src/config/mod.rs, alongside existing configuration files
pub mod archipelago;
```

Seuls les services appelés ont besoin d'une adresse. `analytics` écoute les événements d'`iam` sans
avoir à le joindre pour cela.

## Le Redis commun

Le transport Redis fait passer les événements par la connexion Redis que nomme
`EVENT_STREAM_TRANSPORT_REDIS_CONNECTION`. Les réponses gardées vont dans le magasin de cache
`distributed`, que le paquet déclare avec l'option `distributed-cache` dans `Cargo.toml`
(`features = ["database", "distributed-cache"]`), comme Laravel déclare son magasin `redis`.
`analytics` y garde la liste des permissions d'Ada, et `iam` l'y efface après un changement de rôles.

Ce magasin fonctionne comme le magasin `redis` de Laravel, sauf pour la clé : Laravel écrit devant
chaque clé le préfixe de l'application, `CACHE_PREFIX`, et ce magasin le retire. `analytics` et
`iam` lisent et effacent donc la même clé, `iam:grants:42`.

Le magasin lit le nom de sa connexion Redis dans `DISTRIBUTED_CACHE_CONNECTION`, comme le magasin
`redis` de Laravel lit `REDIS_CACHE_CONNECTION`. Sans cette variable, c'est
`default`, la connexion que décrivent `REDIS_URL` et `REDIS_DB`. Dans l'exemple, `REDIS_URL` désigne
le Redis partagé par les trois services, et `REDIS_DB=5` y choisit la base. Un service dont le Redis
privé n'est pas le Redis commun ajoute une connexion dans `src/config/redis.rs`, comme le montre la
page Redis de la documentation de Laravel Rust, puis donne son nom à
`EVENT_STREAM_TRANSPORT_REDIS_CONNECTION` et à `DISTRIBUTED_CACHE_CONNECTION`.

La connexion `default` sert aussi aux files de jobs sur Redis, car `REDIS_QUEUE_CONNECTION` vaut
`default`. Un service qui met ses jobs sur Redis leur donne une autre connexion : les clés des files
n'ont aucun préfixe d'application, et un service exécuterait les jobs d'un autre.

## L'environnement

```ini
# services/analytics/.env.example
SERVICE_NAME=analytics
SERVER_PORT=8003
DB_CONNECTION=postgres
DATABASE_URL=postgres://postgres@127.0.0.1/analytics
IAM_HOST=http://127.0.0.1:9001
# Use the same values in all services; share RPC_SECRET with the gateway too.
RPC_SECRET=a-long-shared-secret
GATEWAY_SECRET=another-long-secret
EVENT_STREAM_TRANSPORT_DRIVER=redis
# Shared Redis for the event stream and cached RPC answers.
REDIS_URL=redis://127.0.0.1:6379
REDIS_DB=5
EVENT_STREAM_CONSUMER_ON_FAILURE=defer
```

`IAM_HOST` désigne le serveur des appels internes d'`iam`, pas son serveur web. Dans l'exemple,
`iam` configure `RPC_HTTP_PORT=9001` et lance `./iam rpc:serve` pour répondre aux demandes de permissions.
Le serveur web d'`iam`, sur `SERVER_PORT=8001`, reçoit les routes de connexion et d'inscription.

`SERVICE_NAME` est le nom que les autres utilisent. Il apparaît dans l'adresse de ses messages
(`/iam/rpc/1/grants`), sur les événements qu'il émet et sur sa position de lecture dans le flux :
le changer après la mise en production fait relire le flux depuis le début.

## Les tables

Les tables du paquet sont créées avec les vôtres :

```shell
laravel migrate
```

## Et ensuite

Le paquet trouve seul, au démarrage, les fonctions marquées `#[answers]` et `#[stream_handler]`,
comme Laravel Rust trouve les `#[listener]`. Vous n'avez rien à déclarer de plus. En revanche, Rust
ne compile que les modules déclarés : si vous oubliez la ligne `mod`, la fonction est ignorée sans
aucun message.
