---
layout: home

hero:
  name: Laravel Archipelago
  text: Independent Laravel Rust services
  tagline: Signed calls, reliable events and read-only copies between applications that each keep their own data.
  actions:
    - theme: brand
      text: Get started
      link: /en/getting-started/introduction

features:
  - title: Calls on contracts
    details: A service asks another one for an answer with a shared message, validated before it leaves. The HTTP transport signs the call and provides the route that receives the message.
    link: /en/talk/calls
  - title: Reliable events
    details: With outbox sending, the event is stored in the database in the transaction of the work that announces it, then sent after commit. The recovery command resends the events left by a stopped process. A failed handling function can be retried on its own.
    link: /en/talk/events
  - title: Read-only copies
    details: A service keeps in its own database the columns of another service it needs to filter and join, kept up to date by the owner's events.
    link: /en/talk/copies
  - title: Replaceable transports
    details: HTTP carries calls and Redis Streams carries events. For another system, such as NATS, you write a driver, without touching your services' code.
    link: /en/extend/driver
---
