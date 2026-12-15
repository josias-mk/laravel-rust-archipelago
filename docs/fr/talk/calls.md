# Appeler un autre service

Un appel demande quelque chose à un autre service et attend sa réponse. Il sert quand le service a
besoin de la réponse tout de suite ; pour annoncer un fait sans attendre de réponse, publiez plutôt un
[événement](/fr/talk/events). Un appel ne fait pas partie de la transaction de l'appelant : si cette
transaction est annulée, ce que le service appelé a fait reste fait.

Le paquet fournit le message, que le service appelé publie dans `common` ; la fonction qui y répond,
marquée `#[answers]` ; l'envoi, `rpc::send` ; et la réponse gardée, `.remember`. Le transport HTTP
signe chaque appel et sert la route qui le reçoit ([Appels en HTTP](/fr/reference/rpc-http)).

Dans cette page, `analytics` demande à `iam` les permissions d'Ada, l'utilisatrice 42, avec le message
`Grants` :

```
analytics                                   iam
    │                                        │
    │  rpc::send(Grants { user_id: 42 })     │
    │  POST /iam/rpc/1/grants, signé ───────►│
    │                                        │  la fonction grants lit
    │                                        │  les permissions d'Ada
    │◄───── ["analytics.signups.read"] ──────┤
    │                                        │
    │  rpc::send rend Some([…])              │
```

## Envoyer un appel

```rust
// The call IamClient::grants makes, before it remembers the answer.
use archipelago::rpc;
use common::iam::rpc::Grants;

pub async fn grants(user_id: i64) -> laravel::Result<Option<Vec<String>>> {
    rpc::send(Grants { user_id }).await
}
```

`rpc::send` vérifie les règles du message, l'envoie au service que nomme le message et rend sa
réponse : `Some(réponse)`, ou `None` quand le service appelé répond qu'il n'a rien à rendre. Un appel
qui n'aboutit pas rend une erreur ([quand ça échoue](#quand-ca-echoue)). Pour garder la réponse et ne
pas rappeler à chaque fois, ajoutez `.remember(clé, durée)` avant `.await`
([garder une réponse](#garder-une-reponse)).

## Écrire le message

Un appel est un message : une structure qui dérive `Message` et porte `#[rpc]`. Le service appelé la
publie dans `common`, pour que ses appelants puissent l'envoyer. `#[rpc]` dit qui répond et ce qu'il
rend :

| Option | Obligatoire | Rôle | Sans elle |
|---|---|---|---|
| `service` | oui | le service qui répond | erreur de compilation |
| `answer` | oui | le type de la réponse | erreur de compilation |
| `name` | non | le nom du message sur le fil | le nom de la structure en kebab case |
| `version` | non | la version du contenu, à partir de 1 | `1` |

`service` prend un texte ou une constante, comme `Service::Iam.name()`. Sans `name`,
`FindUserByToken` s'appelle `find-user-by-token` sur le fil. Les règles de `laravel::validation`
posées sur les champs sont vérifiées avant l'envoi : un message qui les enfreint n'est pas envoyé.

Chez `iam`, `Grants` demande les permissions d'un utilisateur, et la réponse est la liste de leurs
noms, comme `["analytics.signups.read"]` :

```rust
use laravel::validation::Validate;
use archipelago::rpc::Message;
use serde::{Deserialize, Serialize};

use crate::foundation::enums::Service;

// Permissions granted by the user's roles.
#[derive(Message, Serialize, Deserialize, Validate)]
#[rpc(service = Service::Iam.name(), answer = Vec<String>)]
pub struct Grants {
    #[validate(min_value(1))]
    pub user_id: i64,
}
```

## Y répondre

Le service appelé répond par une fonction asynchrone marquée `#[answers]`. Elle prend le message en
seul paramètre et rend `laravel::Result<Option<Réponse>>`, où `Réponse` est le type `answer` du
message. Le paquet trouve la fonction au démarrage et sert la route qui la reçoit : le service n'écrit
aucune route.

- **`Some(réponse)`** arrive chez l'appelant comme `Some(réponse)` ; **`None`** arrive comme `None`.
- **Une fonction par message et par version** : si deux fonctions répondent au même message, le
  service refuse de démarrer et nomme les deux.
- **À l'arrivée aussi**, le paquet vérifie les règles du message avant d'appeler la fonction : un appel
  écrit dans un autre langage qui les enfreint est refusé.
- **`callers`, obligatoire**, nomme les services qui peuvent appeler cette fonction :
  `#[answers(callers = [Service::Analytics.name()])]`. Un autre service, même déclaré et à la
  signature valide, reçoit 403 ([la signature des appels](/fr/reference/configuration#la-signature-des-appels)).
- **`interceptors = [...]`** ajoute des intercepteurs à cette seule réponse
  ([les intercepteurs](#les-intercepteurs)).

Chez `iam`, la fonction lit les permissions données par les rôles de l'utilisateur, avec les modèles
`Permission`, `Role` et `User` d'`iam` (dans `examples/services/iam/src/models`) :

```rust
use common::foundation::enums::Service;
use common::iam::rpc::Grants;
use laravel::model::Relation;
use archipelago::rpc::answers;

use crate::models::{Permission, Role, User};

#[answers(callers = [Service::Analytics.name()])]
pub async fn grants(message: Grants) -> laravel::Result<Option<Vec<String>>> {
    let names = Permission::query()
        .has_where(Permission::roles, Role::users.exists_where(User::id.eq(message.user_id)))
        .order_by(Permission::name)
        .pluck(Permission::name)
        .await?;

    Ok(Some(names))
}
```

Un utilisateur sans rôle reçoit une liste vide : il n'a aucune permission.

## Où le service appelé répond

L'appelant déclare l'adresse de chaque service qu'il appelle, dans son fichier de configuration. Seuls
les services appelés ont besoin d'une adresse : `analytics` lit les événements d'`iam` sans avoir à le
joindre pour cela.

```rust
use common::foundation::enums::Service;
use laravel::config::{Config, Env};
use archipelago_rpc_http::config::RpcHttp;

pub fn archipelago(config: &mut Config, env: &Env) {
    config
        .section_mut::<RpcHttp>()
        .service(Service::Iam.name(), env.require::<String>("IAM_HOST"));
}
```

Sans `IAM_HOST`, `analytics` ne démarre pas.

`iam` reçoit les appels sur `RPC_HTTP_HOST` et `RPC_HTTP_PORT`, séparés de l'adresse de son serveur
web : placez `RPC_HTTP_HOST` sur l'interface du réseau interne
([le serveur des appels internes](/fr/reference/rpc-http#serveur-des-appels-internes)).
`analytics` règle alors `IAM_HOST` avec l'adresse interne d'`iam`, comme `http://10.0.0.5:9001`.

En production, le serveur web de Laravel Rust refuse une requête dont l'en-tête `Host` n'est pas
l'hôte de son `APP_URL`. Le serveur d'appels ne lit pas cet en-tête : seule la signature décide si un
appel est accepté. Le format exact d'un appel est dans [Appels en HTTP](/fr/reference/rpc-http#sur-le-fil).

## Garder une réponse

`.remember(clé, durée)` rend la réponse gardée sous `clé` si elle existe. Sinon, il envoie l'appel,
garde la réponse pendant `durée` et la rend. Il demande l'option `distributed-cache` de
`laravel-archipelago`.

- **La réponse est gardée dans le type que déclare le message** : le JSON gardé est celui de l'appel.
- **Une liste vide est gardée aussi** ; une absence de réponse (`None`) ne l'est pas.
- **Une valeur gardée qui ne se lit plus** dans le type du message, parce qu'un déploiement a changé ce
  type, fait envoyer l'appel à nouveau.
- **Le magasin** : la réponse va dans le magasin de cache `distributed`, que le paquet ajoute avec
  l'option `distributed-cache`. Ce magasin lit le nom de sa connexion Redis dans
  `DISTRIBUTED_CACHE_CONNECTION` (`default` sans elle), comme le magasin `redis` de Laravel lit
  `REDIS_CACHE_CONNECTION`. Contrairement au magasin `redis` de Laravel, il n'écrit pas le préfixe de
  l'application devant la clé : la clé `iam:grants:42` est la même chez l'appelant qui garde et chez
  le service appelé qui efface.
- **Une autre connexion** : `.connection(nom).remember(clé, durée)` garde sur la connexion Redis
  `nom`.
- **Effacer** : le service qui sait qu'une réponse est périmée l'efface avec
  `cache::store("distributed")?.forget(clé)`.
- **Dans Redis**, la réponse est gardée en JSON du type de réponse du message, sous la clé choisie,
  précédée de `DISTRIBUTED_CACHE_PREFIX` (vide par défaut). Un programme écrit dans un autre langage la
  lit et l'efface de la même façon : `GET iam:grants:42`, `DEL iam:grants:42`.

Gardez ce qui est lu souvent et change rarement. Ne gardez pas ce qui doit être exact à chaque
demande : un jeton qu'on vient de révoquer doit cesser de fonctionner immédiatement.

Dans l'exemple, `IamClient::grants` garde 7 jours la liste des permissions d'un utilisateur, sous la
clé `iam:grants:{id}` que donne `IamCacheKey`. `iam` efface cette réponse quand les rôles de
l'utilisateur changent ([Permissions](/fr/use-cases/access-control)) :

```rust
use archipelago::rpc;
use laravel::time::ToSpan;

use crate::iam::IamCacheKey;
use crate::iam::rpc::Grants;

pub struct IamClient;

impl IamClient {
    pub async fn grants(user_id: i64) -> laravel::Result<Vec<String>> {
        let grants = rpc::send(Grants { user_id })
            .remember(IamCacheKey::grants(user_id).as_str(), 7.days())
            .await?;

        Ok(grants.unwrap_or_default())
    }

    pub async fn has_permission(user_id: i64, permission: &str) -> laravel::Result<bool> {
        Ok(Self::grants(user_id).await?.iter().any(|granted| granted == permission))
    }
}
```

Pour écrire ou effacer sur une autre connexion que celle du magasin `distributed`, un service déclare
un magasin `distributed` sur cette connexion, avec
`StoreConfig::custom("distributed").settings(DistributedStore::new().connection(nom))`, et s'en sert
par son nom, comme de tout magasin de Laravel. C'est ce que fait `iam` pour le Redis que lit la
passerelle ([le module de la passerelle](/fr/use-cases/authentication)).

## Changer un message

L'appelant et le service appelé ne sont pas déployés au même instant. Un champ facultatif en plus ne
gêne personne : les anciens appelants ne l'envoient pas et la version reste la même. Si vous ajoutez
un champ obligatoire, en renommez ou en retirez un, ou changez son sens, un appelant déjà déployé
enverrait une question que le service appelé ne comprend plus. Écrivez alors une nouvelle version à
côté de l'ancienne, avec `version` et le même `name`. Ici, la version 2 de `Grants` ne demande que
les permissions d'un service :

```rust
use laravel::validation::Validate;
use archipelago::rpc::Message;
use serde::{Deserialize, Serialize};

use crate::foundation::enums::Service;

// Version 1 returned permissions for every service.
#[derive(Message, Serialize, Deserialize, Validate)]
#[rpc(service = Service::Iam.name(), name = "grants", version = 2, answer = Vec<String>)]
pub struct GrantsV2 {
    #[validate(min_value(1))]
    pub user_id: i64,
    #[validate(required)]
    pub service: String,
}
```

`name = "grants"` garde l'adresse de la première version : sans lui, elle serait tirée du nom de la
structure, `grants-v2`. La version 1 répond à `POST /iam/rpc/1/grants`, la version 2 à
`POST /iam/rpc/2/grants`.

`iam` répond aux deux, avec une fonction `#[answers]` chacune, tant que des appelants utilisent la
première. Déployez le service appelé d'abord, les appelants ensuite.

## Quand ça échoue

| Situation | Ce que reçoit l'appelant |
|---|---|
| le message ne passe pas ses règles | 422, avant tout envoi |
| pas de réponse en 2 secondes | 503 |
| `RPC_BREAKER_FAILURE_COUNT` échecs d'affilée, si ce réglage est activé | 503 immédiat |
| message ou version inconnus du service appelé | 500 |
| clé privée incorrecte ou appelant non autorisé | 500 |
| adresse du service appelé absente | l'appelant ne démarre pas |

Un appel n'est jamais relancé automatiquement : si la première tentative a abouti chez le service
appelé sans que la réponse revienne, la relancer exécuterait l'action deux fois.

## Les intercepteurs

Un intercepteur implémente `RpcInterceptor`. Sa méthode `outgoing` s'exécute au départ et peut
modifier l'appel, par exemple ses en-têtes. Sa méthode `incoming` s'exécute à l'arrivée, avant la
fonction `#[answers]`, et peut refuser l'appel. L'intercepteur reçoit le nom du service appelé, le
message, la version, le contenu et les en-têtes.

Un service active un intercepteur pour tous ses appels et toutes ses réponses par `with_interceptors`,
ou pour une seule réponse par `#[answers(callers = [...], interceptors = [...])]`, qui ne joue qu'à l'arrivée. Une liste
vide, `#[answers(callers = [...], interceptors = [])]`, n'ajoute aucun intercepteur à cette réponse ; les intercepteurs
de tout le service restent actifs. Le paquet en fournit un, actif seulement quand un service l'ajoute :
`PropagateContext`.

Le paquet met aussi dans les en-têtes de chaque appel qui part un identifiant tiré au hasard,
`call-id`, signé avec le reste : un intercepteur ou une fonction `#[answers]` peut le lire pour
reconnaître l'appel.

### Transmettre le contexte

L'intercepteur `PropagateContext` fait ce que Laravel fait pour un job mis en file : l'appel emporte
les valeurs du contexte Laravel de l'appelant. Sans lui, la réponse s'exécute dans le contexte du
service appelé, qui ne contient pas les valeurs de l'appelant.

Au départ, `PropagateContext` ajoute chaque valeur écrite avec `context::add` aux en-têtes de l'appel,
sous la clé `context.<nom>`. À l'arrivée, il range ces valeurs dans le contexte du service appelé,
avant la fonction `#[answers]`. Les valeurs écrites avec `context::add_hidden` restent dans le
service.

Dans l'exemple, le middleware `set_locale` d'`analytics` range la langue de l'utilisateur dans le
contexte : `context::add("locale", "fr")`. Chaque ligne de journal d'`analytics` porte alors
`locale=fr`, et avec `PropagateContext`, celles d'`iam` aussi pendant qu'il répond :

```
analytics                                   iam
    │                                        │
    │  context::add("locale", "fr")          │
    │                                        │
    │  PropagateContext, au départ :         │
    │  en-tête context.locale = "fr"         │
    │                                        │
    │  Grants { user_id: 42 } ──────────────►│
    │                                        │  PropagateContext, à l'arrivée :
    │                                        │  context::add("locale", "fr")
    │                                        │
    │                                        │  grants lit "fr" ;
    │                                        │  les journaux d'iam portent locale=fr
```

Chaque service l'active pour tout le service, celui qui appelle comme celui qui répond. Placé sur une
seule réponse, avec `#[answers(callers = [...], interceptors = [...])]`, il ne s'exécuterait qu'à l'arrivée et ne
transmettrait rien au départ.

```rust
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use archipelago::rpc::PropagateContext;
use archipelago::{ArchipelagoServiceProvider, WithInterceptors};

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
        })
        .with_interceptors(|interceptors| {
            interceptors.rpc(|rpc| {
                rpc.append(PropagateContext);
            });
        })
}
```

Chaque valeur `context.*` est un texte JSON, signé avec le reste de `X-Rpc-Context` : une valeur
modifiée en route fait refuser l'appel. Un objet passe comme un texte ou un nombre. Un client écrit
dans un autre langage encode chaque valeur en JSON pour l'envoyer et la décode pour la lire, par
exemple en Go :

```go
// Send the caller's locale with the call.
locale, _ := json.Marshal("fr")
context := map[string]string{"call-id": id, "context.locale": string(locale)}
```

## Tester

`rpc::fake()` remplace le service appelé pendant le test : le service testé envoie ses appels comme en
production, et une fonction du test répond à la place d'`iam`.

```rust
// Ada (42) is an analyst; anyone else has no role.
fn grants(message: &Grants) -> Option<Vec<String>> {
    Some(match message.user_id {
        42 => vec!["analytics.signups.read".to_owned()],
        _ => vec![],
    })
}

let calls = rpc::fake().await;
calls.answer::<Grants>(grants);
```

- Le message est vérifié par ses règles avant de partir : `Grants { user_id: 0 }` donne 422 et la
  fonction du test n'est pas appelée.
- Les intercepteurs voient l'appel au départ, comme en production.
- Un message sans réponse prévue fait échouer le test, avec son nom et son contenu.
- `assert_sent`, `assert_not_sent`, `assert_sent_count` et `assert_nothing_sent` vérifient ce qui a
  été envoyé ; `sent()` rend les appels envoyés, avec leurs en-têtes.
- `answer` accepte aussi une réponse fixe, une suite de réponses, `rpc::sequence()`, ou un service en
  panne, `rpc::unavailable()`. Une suite épuisée fait échouer l'appel ; `when_empty(réponse)` donne
  la réponse à rendre ensuite.
- Le faux ne garde aucune réponse : une réponse gardée vit dans le magasin `distributed`. Pour que
  chaque test démarre avec un cache vide et sans Redis, le service de test remplace ce magasin par le
  magasin en mémoire, `config.cache.add_store("distributed", StoreConfig::Memory)`.

## Ensuite

- **Dans le projet d'exemple** : [Permissions](/fr/use-cases/access-control) montre comment `analytics`
  vérifie une permission avec `Grants`, et comment `iam` efface la réponse gardée.
- **Le format d'un appel sur le fil**, pour un programme écrit dans un autre langage :
  [Appels en HTTP](/fr/reference/rpc-http#sur-le-fil).
