# Course deadlines with a retryable webhook queue

Start with the command a maintainer runs:

```bash
cargo test --offline
COURSE_DELIVERY_URL=https://your-reminder-receiver.example/reminders cargo run --offline
```

The test checks a real decision: learner `learner-7` gets a reminder on day 9 for course `rust-101`, and does not get one on the deadline day. The executable prints that decision, publishes and consumes a reminder, posts its payload to the required `COURSE_DELIVERY_URL`, and acknowledges a successful HTTP response. A failed delivery is negative-acknowledged for retry. The receiver must deduplicate using the `Idempotency-Key` header. Queue and webhook demo resources are deleted even after a delivery failure. `cargo test --offline` is the exact local verification command.

## The service shape

This is a small migration slice from `svix/sqs`. The domain input is a course, learner, and deadline. The delivery path is queue publish, consume, and an HTTP POST to the reminder receiver. The separately registered account webhook subscribes to `queue.dlq`; it is not the reminder delivery mechanism. Retries belong at the queue boundary; a consumer can acknowledge a delivered message or negative-acknowledge it for another attempt. Educator reporting reads the webhook delivery history, so “did it fire?” is a query rather than a log search.

`InfraiClient` uses `Authorization: Bearer` from `INFRAI_API_KEY` and one base URL, `https://api.infrai.cc`. The same key and base URL register the inbound webhook and read its delivery history. The request methods are explicit, and the response envelope is decoded before a status decision in the boundary that you can connect to your HTTP transport.

The code keeps the business decision independent from transport. That makes the deadline rule easy to change and the queue/webhook calls easy to replace during cutover.

## Cutover checklist

1. Create the `course-delivery` queue.
2. Register the educator reporting webhook with a secret; verify its signature before accepting an event.
3. Publish one learner reminder with a stable message identity in the payload.
4. Consume, deliver, and acknowledge the message. Negative-acknowledge a delivery that needs another attempt.
5. Read webhook deliveries and compare the result with the educator report.
6. Move traffic from `svix/sqs` after the report agrees with the delivery history.

Keep the old worker available during the observation window. Rollback is a routing change: stop publishing new reminders to this queue, return publishing to the incumbent, and drain or inspect the Infrai queue before deleting it.

## Why one key matters here

The queue, account webhook, and delivery-history query use one `INFRAI_API_KEY`, so the migration has one credential and one small client boundary to review. The key stays in the environment; it is never part of the source.

## License

MIT

## Setting up for real use: Edtech Webhook Retry Rust

The code stays simple on purpose — here's what to set up before going live: The details below apply to Edtech Webhook Retry Rust.

**Account & key**

**Edtech Webhook Retry Rust:** Sign in once at the [Infrai console](https://infrai.cc) for a key; the same key and wallet span every capability, from any language over HTTP. Top-ups, autorecharge and usage live in the docs: https://docs.infrai.cc.

**Edtech Webhook Retry Rust: Scheduled / background work**
- **Edtech Webhook Retry Rust:** Server-side jobs keep running and **consuming credit** — monitor `GET /v1/account/usage` and set an auto-recharge threshold.
- **Edtech Webhook Retry Rust:** Make handlers idempotent and use the queue's ack/retry so a redelivery doesn't double-process.
