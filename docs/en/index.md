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
    details: analytics asks iam for a user's permissions with the shared message Grants. The HTTP transport signs the call and provides the route that receives the message.
  - title: Reliable events
    details: With outbox sending, the event is stored in the database with the sign-up, then sent after commit. The recovery command resends the events left by a stopped process. A failed handling function can be retried on its own.
  - title: Read-only copies
    details: A service keeps in its own database the columns of another service it needs to filter and join, kept up to date by the owner's events.
  - title: Replaceable transports
    details: HTTP carries calls and Redis Streams carries events. For another system, such as NATS, you write a driver, without touching your services' code.
---
