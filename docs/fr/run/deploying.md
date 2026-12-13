# Déployer un service

À la fin de cette page, vous savez ce qu'il faut faire tourner pour un service et ce que le
déploiement doit garantir, quel que soit l'outil.

## Les processus d'un service

Un service est un seul binaire. Sans argument, il sert les demandes HTTP ; avec une commande, il
lance cette commande.

| Processus | Commande | Pour un service qui… |
|---|---|---|
| serveur HTTP | `./iam` | reçoit des demandes HTTP |
| serveur des appels internes | `./iam rpc:serve` | a des réponses `#[answers]` |
| reprise des envois | `./iam stream:publish` | envoie avec `outbox` |
| traitement des événements | `./iam stream:consume` | a des handlers, garde une copie, ou possède des données copiées |
| traitement des files | `./iam queue:work` | met des jobs ou des mails en file |
| planification | `./iam schedule:work` | a des tâches planifiées |

`schedule:work` tourne sans s'arrêter et lance les tâches dues chaque minute. Avec un cron, lancez
plutôt `schedule:run` chaque minute.

Les migrations passent avant le démarrage : `./iam migrate --force`.

Le déploiement de l'exemple dans des conteneurs est dans `examples/deploy/` :
`docker compose -f examples/deploy/compose.yml up --build`.

## Ce que les services doivent avoir en commun

- **`RPC_SECRET`** : un service qui a un autre secret voit tous ses appels refusés.
- **`GATEWAY_SECRET`** : la passerelle signe, les services vérifient.
- **Le Redis de `EVENT_STREAM_TRANSPORT_REDIS_CONNECTION`** : le flux y circule.
- **Le Redis de `DISTRIBUTED_CACHE_CONNECTION`** : le propriétaire d'une donnée y efface les
  réponses que les autres gardent, dans le magasin de cache `distributed`.

Les deux réglages nomment une connexion Redis de Laravel Rust, `default` par défaut. Chaque service
fait pointer cette connexion vers le même serveur et la même base.

## Ce qui doit rester séparé

- **La base de données** de chaque service. Deux services sur la même base finissent par lire les
  tables l'un de l'autre.
- **La base Redis des files.** Les clés des files n'ont aucun préfixe d'application : donnez à chaque
  service un `REDIS_DB` différent de celui du Redis commun.

## Réseau

- Seule la passerelle est exposée au public.
- Les adresses `/{service}/rpc/…` ne passent jamais par elle.
- Lancez `rpc:serve` pour recevoir les appels signés. Il écoute sur `RPC_HTTP_HOST` et
  `RPC_HTTP_PORT` : donnez à `RPC_HTTP_HOST` l'adresse de l'interface du réseau interne. Le serveur
  web refuse toujours les appels internes ; le serveur d'appels refuse les routes applicatives
  ([configuration du serveur](/fr/reference/rpc-http#serveur-des-appels-internes)).

## Plusieurs instances

- Le routage vers les instances relève de votre passerelle ou de votre infrastructure réseau. Le
  paquet ne fournit pas de répartiteur de demandes HTTP.
- Si un service active [`RetryGuard`](/fr/talk/calls#refuser-un-appel-deja-recu), réglez
  `CACHE_STORE` sur `redis` ou `database`. Sinon chaque instance garde pour elle les appels déjà
  reçus, et un appel copié peut être rejoué sur une autre.
- Si vous lancez `stream:consume` sur plusieurs instances d'un service, ce qui se passe dépend du
  serveur qui transporte les événements (Redis, NATS…). Avec Redis, les événements se répartissent
  entre les instances, et l'ordre n'est plus garanti
  ([Flux d'événements Redis](/fr/reference/stream-redis#garanties)).

## Arrêt

Sur `SIGTERM`, la commande `stream:consume` reçoit une demande d'arrêt et laisse le traitement en
cours se terminer. Configurez le délai d'arrêt du gestionnaire de processus pour couvrir la durée de
ce traitement avant l'envoi d'un signal d'arrêt forcé. Ce délai dépend du travail effectué par les
handlers de votre application, les fonctions qui traitent les événements reçus.

## Ordre de déploiement

| Changement | Déployer d'abord |
|---|---|
| nouvelle version d'un message | le service qui répond |
| nouvelle version d'un événement | les services qui écoutent |
| nouveau service qui garde une copie | lui, puis `shadows:want` |
