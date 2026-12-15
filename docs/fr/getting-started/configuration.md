# Configuration

## L'environnement

Les valeurs simples viennent du `.env` :

```ini
SERVICE_NAME=analytics
IAM_HOST=http://127.0.0.1:9001
# The key analytics signs its calls with, written by `rpc:keys`.
RPC_SIGN_KEY=2222222222222222222222222222222222222222222222222222222222222222
# How calls travel: http.
RPC_DRIVER=http
# How events travel: redis or memory.
EVENT_STREAM_TRANSPORT_DRIVER=redis
# How events leave: outbox (kept in the database until sent) or direct.
EVENT_STREAM_PUBLISHER_DRIVER=outbox
# How events are received: direct, or inbox (kept in the database until handled).
EVENT_STREAM_CONSUMER_DRIVER=direct
REDIS_URL=redis://127.0.0.1:6379
REDIS_DB=5
```

| Réglage | Valeurs | Par défaut |
|---|---|---|
| `RPC_DRIVER` | `http`, ou le nom d'un autre [pilote](/fr/extend/driver) | `http` |
| `EVENT_STREAM_TRANSPORT_DRIVER` | `redis`, `memory` | `redis` |
| `EVENT_STREAM_PUBLISHER_DRIVER` | `outbox` (bibliothèque `…-publisher-outbox`), `direct` | `outbox` |
| `EVENT_STREAM_CONSUMER_DRIVER` | `direct`, `inbox` (bibliothèque `…-consumer-inbox`) | `direct` |

Un pilote choisi sans sa bibliothèque empêche le service de démarrer.

- **`SERVICE_NAME`** est le nom que les autres utilisent : il apparaît dans l'adresse de ses messages
  (`/iam/rpc/1/grants`), sur ses événements et sur sa position de lecture dans le flux. Le changer
  après la mise en production fait relire le flux depuis le début.
- **`IAM_HOST`** est l'adresse du serveur des appels d'`iam`, pas de son serveur web.

Tous les réglages sont dans [la référence de la configuration](/fr/reference/configuration).

## Le fichier de configuration

Le fichier de configuration déclare ce qui ne tient pas dans une variable, comme l'adresse de chaque
service appelé et les copies à garder :

```rust
pub fn archipelago(config: &mut Config, env: &Env) {
    config.section_mut::<RpcHttp>().service("iam", env.require::<String>("IAM_HOST"));
    config.section_mut::<Archipelago>().keep::<UserShadow>();
}
```

## Le Redis commun

Le flux passe par la connexion Redis que nomme `EVENT_STREAM_TRANSPORT_REDIS_CONNECTION`, `default` par
défaut, celle que décrivent `REDIS_URL` et `REDIS_DB`. Les files de jobs utilisent aussi `default` : un
service qui met ses jobs sur Redis leur donne une autre connexion, car leurs clés n'ont pas de préfixe
d'application.

## Ce qui est commun ou séparé entre les services

- **À partager** : le Redis du flux et des réponses gardées, et, pour chaque service qui envoie des
  appels, sa clé de vérification, donnée aux services qu'il appelle : `iam` reçoit
  `RPC_ANALYTICS_VERIFY_KEY` et `RPC_GATEWAY_VERIFY_KEY` ([la signature des appels](/fr/reference/configuration#la-signature-des-appels)).
- **Séparé pour chaque service** : sa base de données, la base Redis de ses files et son `RPC_SIGN_KEY`,
  qui ne quitte jamais le service.

## La bibliothèque commune

Les messages, les événements et la forme des copies vont dans une bibliothèque Rust dont tous les
services dépendent, `common` dans l'exemple. Un service n'importe jamais le code d'un autre :
`analytics` envoie `Grants` sans dépendre des modèles d'`iam`. La logique métier, les modèles et les
contrôleurs n'y vont pas.

Un service reçoit une nouvelle version de `common` quand il est reconstruit : pendant un déploiement,
deux versions d'un contrat existent, d'où les versions des messages et des événements.
