# Introduction

Laravel Archipelago provides the foundations for distributed services written with Laravel Rust to
communicate: exchanging calls and events, and keeping local copies of other services' data.

The package provides a signed HTTP transport for calls and a Redis Streams transport for events. A
transport is the component that carries requests or events between applications. The package's
interfaces let you write another transport without changing the calls, or the functions that answer
requests or handle events.

| Need | Means | Page |
|---|---|---|
| the answer now, to go on | a call | [Calls](/en/talk/calls) |
| let others know something happened | an event | [Events](/en/talk/events) |
| read another's rows next to your own | a copy | [Copies](/en/talk/copies) |

## The example project

The examples in this documentation come from a project of four applications: a gateway, `iam` which
owns the users, `notifications` which writes to them and `analytics` which computes statistics. Ada is
a user of `iam`, with identifier 42. The complete code is in the repository's `examples/` folder; the
[use cases](/en/use-cases/authentication) show the parts of it that combine several features of the
package.

## Call, event or copy?

- **A call** is for when the service can't go on without the answer. For example, `analytics` asks
  `iam` for Ada's permissions before showing her its figures. The call isn't part of the caller's
  transaction. If the called service is down and no answer is remembered, the call fails.
- **An event** is for when the service doesn't wait for what the others do with the information. For
  example, `iam` announces Ada's signup, and `notifications` sends her a welcome mail. If sending the
  mail fails at `notifications`, Ada's signup stays done at `iam`.
- **A copy** is for when a service must list, filter, sort or join another's data with its own tables.
  For example, `notifications` keeps in its database a copy of `iam`'s users, and reads Ada's name and
  address there, even when `iam` is down. A change made at `iam` only shows in the copy once
  `notifications` has handled its announcement.

| Situation | Choice |
|---|---|
| a value that must be exact right now | call |
| read another service's data without calling it, or join it with your own | copy |
| work to trigger elsewhere | event |
| work whose result you need | call |

## The patterns applied

- **Transactional outbox, optional.** The event is written in the same transaction as the data it
  announces, and can be sent again if it was lost between the commit and the send.
- **Protection against new deliveries.** The consumer, the component that receives events and runs
  the handlers, remembers successful handling. With `direct`, the `HandleOnce` interceptor asks for this
  record after the handler succeeds. With `inbox`, the consumer keeps received events in the
  database and commits the handling state with the handler's writes.
- **Copy through events.** The owner announces each change, and those that keep a copy apply it on
  their side.
- **Versioned contracts.** Each message and each event carries a version of its contents, to tell,
  for example, an old `id` field from its replacement `user_id`.
- **Circuit breaker, opt-in.** A service that stops answering can be put aside for a few seconds,
  instead of holding back everyone that calls it.

## What the package leaves to you

Code layout, models, controllers, response format and authentication remain yours. Your action
creates the user and emits `UserRegistered`; the publisher waits for the transaction to commit before
sending. A rolled-back signup is therefore not announced to the other applications. The gateway,
orchestration and deployment stay outside the package.

## The words used

| Word | Meaning |
|---|---|
| service | an application that owns part of the data |
| contract | the shared shape of a message, an event or a copy |
| message | the data of a call, such as `Grants` |
| event | a fact a service announces, such as `UserRegistered` |
| stream | the channel events travel on |
| envelope | the JSON that carries an event |
| copy | another service's rows, read-only, such as `UserShadow` |
| handler | a function that handles an event, such as `send_welcome` |
| transport | the component that sends and receives over HTTP, Redis or another system |
| publisher | the component that takes charge of sending an emitted event (`outbox` or `direct`) |
| consumer | the component that receives events and runs their handlers (`direct` or `inbox`) |
| driver | an implementation chosen by its name in the configuration |
