//! Per-client test responses; an unexpected request never reaches the network.
use super::{AuthClient, Error, RequestBuilder, Zeroizing};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;

pub(crate) struct Response {
    pub(crate) url: String,
    pub(crate) status: u16,
    pub(crate) body: String,
}

#[derive(Default)]
struct State {
    remaining: VecDeque<Response>,
    requested: Vec<String>,
    license_refresh: Option<Response>,
}

#[derive(Clone)]
pub(crate) struct Transport(Arc<Mutex<State>>);

impl Transport {
    pub(crate) fn new(responses: Vec<Response>) -> Self {
        Self(Arc::new(Mutex::new(State {
            remaining: responses.into(),
            requested: vec![],
            license_refresh: None,
        })))
    }

    pub(super) fn request(
        &self,
        request: RequestBuilder,
        cancel: &CancellationToken,
    ) -> Result<(u16, Zeroizing<String>), Error> {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let request = request.build().map_err(|_| Error::InvalidResponse)?;
        let mut state = self.0.lock().map_err(|_| Error::InvalidResponse)?;
        let url = request.url().as_str().to_owned();
        state.requested.push(url.clone());
        let response = if state.remaining.front().is_some_and(|response| response.url == url) {
            state.remaining.pop_front()
        } else if state.license_refresh.as_ref().is_some_and(|response| response.url == url) {
            state.license_refresh.take()
        } else {
            state.remaining.pop_front()
        }.ok_or(Error::InvalidResponse)?;
        if request.method() != reqwest::Method::GET
            || url != response.url
            || response.body.len() > super::MAX_RESPONSE
        {
            return Err(Error::InvalidResponse);
        }
        Ok((response.status, Zeroizing::new(response.body)))
    }

    // Repeat HTTP documents only; every request still consumes and validates its own response.
    pub(crate) fn repeat_first_pending_for_fixture(&self, additional_rounds: usize) {
        assert!(additional_rounds <= 8);
        let mut state = self.0.lock().unwrap();
        assert!(state.requested.is_empty());
        let response = state.remaining.front().expect("original first pending response");
        let original = Response { url: response.url.clone(), status: response.status, body: response.body.clone() };
        for _ in 0..additional_rounds {
            state.remaining.push_back(Response {
                url: original.url.clone(), status: original.status, body: original.body.clone(),
            });
        }
    }

    // A long loopback run can cross the production license cache interval.
    // Its optional refresh must not consume a mandatory signed policy reply.
    pub(crate) fn allow_one_license_refresh_for_fixture(&self) {
        let mut state = self.0.lock().unwrap();
        assert!(state.requested.is_empty() && state.license_refresh.is_none());
        let response = state.remaining.get(1).expect("original license response");
        assert!(response.url.starts_with("https://docs.qq.com/dop-api/opendoc?"));
        state.license_refresh = Some(Response {
            url: response.url.clone(), status: response.status, body: response.body.clone(),
        });
    }

    pub(crate) fn completed(&self) -> (usize, Vec<String>) {
        let state = self.0.lock().unwrap();
        (state.remaining.len(), state.requested.clone())
    }
}

impl AuthClient {
    pub(crate) fn with_scripted(transport: Transport) -> Result<Self, Error> {
        let mut client = Self::new()?;
        client.scripted = Some(transport);
        Ok(client)
    }
}
