---
layout: home

hero:
  name: Laravel Archipelago
  text: Des services Laravel Rust indépendants
  tagline: Des appels signés, des événements fiables et des copies en lecture seule entre des applications qui gardent chacune leurs données.
  actions:
    - theme: brand
      text: Commencer
      link: /fr/getting-started/introduction

features:
  - title: Des appels sur contrats
    details: Un service demande une réponse à un autre par un message partagé, validé avant de partir. Le transport HTTP signe l'appel et fournit la route qui reçoit le message.
    link: /fr/talk/calls
  - title: Des événements fiables
    details: Avec l'envoi outbox, l'événement est conservé en base dans la transaction du travail qui l'annonce, puis envoyé après validation. La commande de reprise renvoie les événements laissés par un processus arrêté. Une fonction de traitement en échec peut être relancée seule.
    link: /fr/talk/events
  - title: Des copies en lecture seule
    details: Un service garde dans sa base les colonnes d'un autre dont il a besoin pour filtrer et joindre, tenues à jour par les événements du propriétaire.
    link: /fr/talk/copies
  - title: Des transports remplaçables
    details: HTTP porte les appels et Redis Streams les événements. Pour un autre système, comme NATS, vous écrivez un pilote, sans toucher au code de vos services.
    link: /fr/extend/driver
---
