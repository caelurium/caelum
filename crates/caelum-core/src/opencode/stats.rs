use super::{OpenCodeError, OpenCodeProvider, OpenCodeServer};
use crate::telemetry::Prices;
use caelum_protocol::{OpenCodeStats, OpenCodeStatsFilter, OpenCodeStatsProject};
use reqwest::Method;
use serde_json::Value;
use std::{path::Path, sync::Arc};

impl OpenCodeServer {
    pub(super) fn remember_prices(&self, models: &[Value]) -> Arc<Prices> {
        let prices = Arc::new(Prices::from_models(models));
        *self.prices.lock().unwrap_or_else(|e| e.into_inner()) = Some(prices.clone());
        prices
    }
}

impl OpenCodeProvider {
    /// Reuse the checkout's model catalogue. Opening Usage before the
    /// composer can fill it, but never start a server just to look up prices.
    pub(crate) fn stats_prices(&self, project: &str) -> Option<Arc<Prices>> {
        let slot = self
            .inner
            .lock_servers()
            .as_ref()?
            .get(Path::new(project))?
            .clone();
        let server = slot.current()?;
        if let Some(prices) = server.prices.lock().ok()?.clone() {
            return Some(prices);
        }
        let query = [("location[directory]", project.to_owned())];
        let models = server
            .request_json(Method::GET, "/api/model", &query, None)
            .ok()?;
        Some(server.remember_prices(models["data"].as_array()?))
    }

    pub fn stats_projects(
        &self,
        project_path: impl AsRef<Path>,
    ) -> Result<Vec<OpenCodeStatsProject>, OpenCodeError> {
        let project = self.project(project_path)?;
        let server = self.server(&project)?;
        let response = server.request_json(
            Method::GET,
            "/api/project",
            &[("archived", "true".to_owned())],
            None,
        )?;
        serde_json::from_value(response)
            .map_err(|error| OpenCodeError::Protocol(format!("invalid project list: {error}")))
    }

    pub fn session_stats(
        &self,
        project_path: impl AsRef<Path>,
        filter: &OpenCodeStatsFilter,
    ) -> Result<OpenCodeStats, OpenCodeError> {
        if matches!((filter.from, filter.to), (Some(from), Some(to)) if from >= to) {
            return Err(OpenCodeError::Protocol(
                "stats end must be after start".into(),
            ));
        }
        let project = self.project(project_path)?;
        let server = self.server(&project)?;
        let mut query = vec![("tools", "none".to_owned())];
        if let Some(from) = filter.from {
            query.push(("from", from.to_string()));
        }
        if let Some(to) = filter.to {
            query.push(("to", to.to_string()));
        }
        if let Some(project) = &filter.project {
            query.push(("project", project.clone()));
        }
        if let Some(timezone) = &filter.timezone {
            query.push(("timezone", timezone.clone()));
        }
        let response =
            server.request_json(Method::GET, "/api/experimental/session/stats", &query, None)?;
        serde_json::from_value(super::response_data(response).unwrap_or_default())
            .map_err(|error| OpenCodeError::Protocol(format!("invalid statistics: {error}")))
    }
}
