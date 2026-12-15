# Introduction

Laravel Archipelago fournit les fondations pour faire communiquer des services distribués écrits
avec Laravel Rust : échanger des appels et des événements, et maintenir des copies locales des
données d'autres services.

Le paquet fournit un transport HTTP signé pour les appels et un transport Redis Streams pour les
événements. Un transport est le composant qui fait passer les demandes ou les événements entre les
applications. Les interfaces du paquet permettent d'écrire un autre transport sans changer les
appels ni les fonctions qui répondent aux demandes ou traitent les événements.

| Besoin | Moyen | Page |
|---|---|---|
| la réponse maintenant, pour continuer | un appel | [Appels](/fr/talk/calls) |
| faire savoir qu'une chose s'est produite | un événement | [Événements](/fr/talk/events) |
| lire les lignes d'un autre à côté des siennes | une copie | [Copies](/fr/talk/copies) |

## Le projet d'exemple

Les exemples de cette documentation viennent d'un projet de quatre applications : une passerelle,
`iam` qui possède les utilisateurs, `notifications` qui leur écrit et `analytics` qui calcule des
statistiques. Ada est une utilisatrice d'`iam`, d'identifiant 42. Le code complet est dans le dossier
`examples/` du dépôt ; les [cas d'usage](/fr/use-cases/authentication) en montrent les parties qui
combinent plusieurs fonctions du paquet.

## Appel, événement ou copie ?

- **Un appel** sert quand le service ne peut pas continuer sans la réponse. Par exemple, `analytics`
  demande à `iam` les permissions d'Ada avant de lui montrer ses chiffres. L'appel ne fait pas partie de
  la transaction de l'appelant. Si le service appelé est arrêté et qu'aucune réponse n'est gardée,
  l'appel échoue.
- **Un événement** sert quand le service n'attend pas ce que les autres font de l'information. Par
  exemple, `iam` annonce l'inscription d'Ada, et `notifications` lui envoie un mail de bienvenue. Si
  l'envoi du mail échoue chez `notifications`, l'inscription d'Ada reste faite chez `iam`.
- **Une copie** sert quand un service doit lister, filtrer, trier ou joindre les données d'un autre
  avec ses propres tables. Par exemple, `notifications` garde dans sa base une copie des utilisateurs
  d'`iam`, et y lit le nom et l'adresse d'Ada, même quand `iam` est arrêté. Une modification faite chez
  `iam` n'apparaît dans la copie qu'une fois son annonce traitée par `notifications`.

| Situation | Choix |
|---|---|
| une valeur qui doit être exacte à l'instant | appel |
| lire les données d'un autre service sans l'appeler, ou les joindre aux siennes | copie |
| un travail à déclencher ailleurs | événement |
| un travail dont il faut connaître le résultat | appel |

## Les patrons appliqués

- **Boîte d'envoi transactionnelle, en option.** L'événement est écrit dans la même transaction que
  les données qu'il annonce, et peut être renvoyé s'il s'est perdu entre la validation et l'envoi.
- **Protection contre les nouvelles livraisons.** Le consumer, le composant qui reçoit les événements
  et lance les handlers, mémorise les traitements réussis. Avec `direct`, l'intercepteur `HandleOnce`
  demande cette mémorisation après la réussite du handler. Avec `inbox`, le consumer conserve les
  événements reçus en base et valide l'état du traitement avec les écritures du handler.
- **Copie par événements.** Le propriétaire annonce chaque changement, et ceux qui gardent une copie
  l'appliquent chez eux.
- **Contrats versionnés.** Chaque message et chaque événement porte une version de son contenu,
  pour distinguer, par exemple, un ancien champ `id` de son remplaçant `user_id`.
- **Disjoncteur, à activer.** Un service qui ne répond plus peut être mis à l'écart quelques
  secondes, au lieu de retenir tous ceux qui l'appellent.

## Ce que le paquet vous laisse

Le rangement du code, les modèles, les contrôleurs, le format des réponses et l'authentification
restent les vôtres. Votre action crée l'utilisateur et émet `UserRegistered` ; le publisher attend la
validation de la transaction avant l'envoi. Une inscription annulée n'est donc pas annoncée aux
autres applications. La passerelle, l'orchestration et le déploiement restent hors du paquet.

## Les mots employés

| Mot | Sens |
|---|---|
| service | une application qui possède une partie des données |
| contrat | la forme partagée d'un message, d'un événement ou d'une copie |
| message | les données d'un appel, comme `Grants` |
| événement | un fait qu'un service annonce, comme `UserRegistered` |
| flux | le canal où circulent les événements |
| enveloppe | le JSON qui transporte un événement |
| copie | des lignes d'un autre service, en lecture seule, comme `UserShadow` |
| handler | une fonction qui traite un événement, comme `send_welcome` |
| transport | le composant qui envoie et reçoit par HTTP, Redis ou un autre système |
| publisher | le composant qui prend en charge l'envoi d'un événement émis (`outbox` ou `direct`) |
| consumer | le composant qui reçoit les événements et lance leurs handlers (`direct` ou `inbox`) |
| pilote | une implémentation choisie par son nom dans la configuration |
