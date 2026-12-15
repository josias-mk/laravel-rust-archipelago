# Installation

```toml
[dependencies]
laravel-archipelago = { version = "0.5", features = ["database", "distributed-cache"] }
laravel-archipelago-rpc-http = "0.5"
laravel-archipelago-stream-transport-redis = "0.5"
laravel-archipelago-stream-publisher-outbox = "0.5"
```

| Bibliothèque | Contenu |
|---|---|
| `laravel-archipelago` | contrats, appels, événements, copies |
| `laravel-archipelago-rpc-http` | appels en HTTP signé |
| `laravel-archipelago-stream-transport-redis` | événements sur Redis Streams |
| `laravel-archipelago-stream-publisher-outbox` | stockage des événements avant envoi et reprise des envois |
| `laravel-archipelago-stream-consumer-inbox` | stockage des événements reçus avant leur traitement |

Installez seulement les bibliothèques dont le service se sert. Pour un autre système que HTTP ou
Redis, comme NATS, voyez [les pilotes](/fr/extend/driver).

`laravel-archipelago` a deux options Cargo (`features`), à activer selon ce que fait le service :

- **`database`**, pour garder une [copie](/fr/talk/copies) des données d'un autre service. La copie est
  une table de la base du service : l'application doit avoir un pilote de base de données de Laravel
  Rust.
- **`distributed-cache`**, pour garder les réponses d'appels avec
  [`.remember`](/fr/talk/calls#garder-une-reponse). Elle ajoute le magasin de cache `distributed`, sur
  Redis.

Une passerelle qui envoie seulement des appels, sans copie ni réponse gardée, n'active aucune des deux.

## Les fournisseurs

Chaque bibliothèque a son fournisseur, que le service enregistre :

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(ArchipelagoServiceProvider);
        providers.add(RpcHttpServiceProvider);
        providers.add(RedisStreamServiceProvider);
        providers.add(OutboxPublisherServiceProvider);
    })
    .with_config(archipelago)
```

Le paquet trouve seul, au démarrage, les fonctions marquées `#[answers]` et `#[stream_handler]`,
comme Laravel Rust trouve les `#[listener]`. Rust ne compile que les modules déclarés : une fonction
dans un fichier sans ligne `mod` est ignorée sans message.

## Les tables

Les tables du paquet (l'outbox, l'inbox, les copies) sont créées avec les vôtres, par
`laravel migrate`.
