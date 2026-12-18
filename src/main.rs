use delivery_service::{decide_delivery, CourseDelivery, InfraiClient};
use serde_json::Value;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let delivery = CourseDelivery {
        course_id: "rust-101".to_string(),
        learner_id: "learner-7".to_string(),
        deadline_day: 10,
        today_day: 9,
    };
    println!("{:?}: {}", decide_delivery(&delivery), delivery.course_id);
    let delivery_url = std::env::var("COURSE_DELIVERY_URL")
        .map_err(|_| "COURSE_DELIVERY_URL is required (HTTP reminder receiver)")?;
    let client = InfraiClient::from_env()?;
    let queue = format!("course-delivery-{}", std::process::id());
    let webhook_url = "https://api.infrai.cc/v1/account/webhooks/deliveries";
    let queue_response = client.create_queue(&queue)?;
    println!("queue: {queue_response}");
    let mut webhook_id = None;
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let webhook_response = client.register_webhook(webhook_url, "[\"queue.dlq\"]", "course-delivery-secret")?;
        let id = id_from(&webhook_response)?;
        webhook_id = Some(id.clone());
        println!("webhook: {webhook_response}");
        println!("publish: {}", client.publish(&queue, &serde_json::json!({
            "course_id": delivery.course_id, "learner_id": delivery.learner_id
        }).to_string())?);
        client.deliver_next(&queue, &delivery_url)?;
        println!("reminder delivered and acknowledged");
        println!("deliveries: {}", client.delivery_history(&id)?);
        Ok(())
    })();
    // Attempt both cleanups even if processing or either deletion fails.
    let webhook_cleanup = webhook_id.as_deref().map(|id| client.delete_webhook(id)).transpose();
    let queue_cleanup = client.delete_queue(&queue);
    webhook_cleanup?;
    queue_cleanup?;
    result?;
    Ok(())
}

fn id_from(response: &str) -> Result<String, Box<dyn std::error::Error>> {
    let value: Value = serde_json::from_str(response)?;
    value.pointer("/data/id").and_then(Value::as_str).map(str::to_owned)
        .or_else(|| value.pointer("/data/webhook_id").and_then(Value::as_str).map(str::to_owned))
        .ok_or_else(|| "webhook response did not contain data.id or data.webhook_id".into())
}
