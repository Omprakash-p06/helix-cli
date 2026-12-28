use super::*;
use std::time::Duration;
use tokio::time::Instant;
pub(super) async fn coalesce(mut input: mpsc::Receiver<RuntimeUiEvent>, out: Sender) {
    let mut buffer = String::new();
    let mut thinking = false;
    let mut deadline = Instant::now();
    loop {
        let next = tokio::select! {
            biased;
            () = tokio::time::sleep_until(deadline), if !buffer.is_empty() => Some(TokenDelta(String::new())),
            event = input.recv() => event,
        };
        let kind = matches!(next, Some(ThinkingDelta(_)));
        if !buffer.is_empty()
            && (Instant::now() >= deadline
                || kind != thinking
                || !matches!(next, Some(TokenDelta(_) | ThinkingDelta(_))))
        {
            let text = std::mem::take(&mut buffer);
            if out
                .send(if thinking {
                    ThinkingDelta(text)
                } else {
                    TokenDelta(text)
                })
                .await
                .is_err()
            {
                break;
            }
        }
        match next {
            Some(TokenDelta(text) | ThinkingDelta(text)) => {
                if buffer.is_empty() {
                    deadline = Instant::now() + Duration::from_millis(16);
                    thinking = kind
                }
                buffer.push_str(&text)
            }
            Some(event) => {
                if out.send(event).await.is_err() {
                    break;
                }
            }
            None => break,
        }
    }
}
