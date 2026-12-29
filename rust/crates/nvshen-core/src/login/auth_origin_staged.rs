//! Original request builders and policy parsing, with bounded per-client staged replies.
use super::{AuthClient, Error, RequestBuilder, Zeroizing};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

pub(crate) struct Pause {
    reached: Semaphore,
    released: Semaphore,
}

impl Pause {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            reached: Semaphore::new(0),
            released: Semaphore::new(0),
        })
    }

    pub(crate) async fn wait(&self) {
        tokio::time::timeout(std::time::Duration::from_secs(15), self.reached.acquire())
            .await
            .expect("The original HTTP stage did not start")
            .unwrap()
            .forget();
    }

    pub(crate) fn release(&self) {
        self.released.add_permits(1);
    }
}

pub(crate) struct Stage {
    pub(crate) method: reqwest::Method,
    pub(crate) url: String,
    pub(crate) status: u16,
    pub(crate) body: String,
    pub(crate) pause: Option<Arc<Pause>>,
}

struct Captured {
    url: String,
    body: Zeroizing<Vec<u8>>,
}

struct State {
    remaining: VecDeque<Stage>,
    requested: Vec<Captured>,
}

#[derive(Clone)]
pub(crate) struct Transport(Arc<Mutex<State>>);

impl Transport {
    pub(crate) fn new(stages: Vec<Stage>) -> Self {
        Self(Arc::new(Mutex::new(State {
            remaining: stages.into(),
            requested: vec![],
        })))
    }

    pub(super) async fn request(
        &self,
        request: RequestBuilder,
        cancel: &CancellationToken,
    ) -> Result<(u16, Zeroizing<String>), Error> {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let request = request.build().map_err(|_| Error::InvalidResponse)?;
        let response = {
            let mut state = self.0.lock().map_err(|_| Error::InvalidResponse)?;
            state.requested.push(Captured {
                url: request.url().as_str().to_owned(),
                body: Zeroizing::new(
                    request
                        .body()
                        .map(|body| body.as_bytes().ok_or(Error::InvalidResponse))
                        .transpose()?
                        .unwrap_or(&[])
                        .to_vec(),
                ),
            });
            let stage = state.remaining.pop_front().ok_or(Error::InvalidResponse)?;
            let mut actual = request.url().clone();
            actual.set_query(None);
            if request.method() != stage.method
                || actual.as_str() != stage.url
                || stage.body.len() > super::MAX_RESPONSE
            {
                return Err(Error::InvalidResponse);
            }
            stage
        };
        if let Some(pause) = response.pause {
            pause.reached.add_permits(1);
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(Error::Cancelled),
                result = tokio::time::timeout(
                    std::time::Duration::from_secs(15),
                    pause.released.acquire(),
                ) => result.map_err(|_| Error::Timeout)?
                    .map_err(|_| Error::InvalidResponse)?.forget(),
            }
        }
        Ok((response.status, Zeroizing::new(response.body)))
    }

    // Each real prepared entry checks the version again after source preparation.
    // Repeat only that document; every native policy call consumes its own reply.
    pub(crate) fn repeat_first_pending_for_fixture(&self, additional_rounds: usize) {
        assert!(additional_rounds <= 8);
        let mut state = self.0.lock().unwrap();
        assert!(state.requested.is_empty());
        let first = state.remaining.front().expect("original first policy response");
        let repeated = (first.method.clone(), first.url.clone(), first.status, first.body.clone());
        assert!(first.pause.is_none());
        for _ in 0..additional_rounds {
            state.remaining.push_back(Stage { method: repeated.0.clone(), url: repeated.1.clone(),
                status: repeated.2, body: repeated.3.clone(), pause: None });
        }
    }

    pub(crate) fn completed(&self) -> (usize, Vec<String>) {
        let state = self.0.lock().unwrap();
        (
            state.remaining.len(),
            state
                .requested
                .iter()
                .map(|request| request.url.clone())
                .collect(),
        )
    }

    pub(crate) fn request_body(&self, index: usize) -> Zeroizing<Vec<u8>> {
        self.0.lock().unwrap().requested[index].body.clone()
    }
}

impl AuthClient {
    pub(crate) fn with_origin_staged(transport: Transport) -> Result<Self, Error> {
        let mut client = Self::new()?;
        client.origin_staged = Some(transport);
        Ok(client)
    }
}
