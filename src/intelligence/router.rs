//! Chooses who answers a request.
//!
//! What may be sent where comes first and is never weighed against anything.
//! Only among those that are left do health, speed, quality and what remains of
//! the free allowance decide. There is no fixed order.

use futures::StreamExt as _;
use futures::stream::FuturesUnordered;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::provider::{Completion, Message, Model, ModelError, Request};
use crate::app::Snapshot;
use crate::config::{AiProvider, Config, ServedModel};
use crate::speech::session::Future_;

/// Services asked for one completion, one after another.
const ATTEMPTS: usize = 3;
/// No further attempt is started after this.
const LAST_START: Duration = Duration::from_secs(30);
/// Somebody else is asked as well if an answer takes longer than this.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long half of a bad impression lasts, in seconds.
const FORGIVING: f64 = 600.0;
const DAY: i64 = 86_400;
/// Longer pauses are told as "not today".
const LONGEST_WAIT: i64 = 3600;

/// Sends one request to one service, replaceable in tests.
pub trait Backend: Send + Sync {
    fn ask<'a>(
        &'a self,
        provider: &'a AiProvider,
        model: &'a ServedModel,
        request: &'a Request,
    ) -> Future_<'a, Result<Completion, ModelError>>;
}

#[derive(Debug, Clone, Copy)]
struct Impression {
    /// From 0 to 1, of late.
    success: f64,
    milliseconds: Option<f64>,
    at: i64,
    paused: i64,
}

impl Default for Impression {
    fn default() -> Self {
        Self {
            success: 1.0,
            milliseconds: None,
            at: 0,
            paused: 0,
        }
    }
}

impl Impression {
    fn success_at(&self, now: i64) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "seconds")]
        let age = (now - self.at).max(0) as f64;
        1.0 - (1.0 - self.success) * 0.5_f64.powf(age / FORGIVING)
    }

    fn learn(&mut self, now: i64, success: bool, milliseconds: Option<f64>) {
        self.success = self.success_at(now) * 0.7 + if success { 0.3 } else { 0.0 };
        self.at = now;
        if let Some(new) = milliseconds {
            self.milliseconds = Some(self.milliseconds.map_or(new, |old| old * 0.7 + new * 0.3));
        }
    }
}

#[derive(Debug, Default)]
struct Account {
    paused: i64,
    why: Option<String>,
    day: i64,
    requests: u32,
}

#[derive(Default)]
struct State {
    /// What was learned under another configuration does not count.
    config: Option<Arc<Config>>,
    accounts: HashMap<String, Account>,
    impressions: HashMap<(String, String), Impression>,
}

pub struct Router<B> {
    backend: B,
    config: Arc<Snapshot<Config>>,
    state: Mutex<State>,
}

struct Route<'a> {
    name: &'a str,
    provider: &'a AiProvider,
    model: ServedModel,
}

impl<B: Backend> Router<B> {
    pub fn new(backend: B, config: Arc<Snapshot<Config>>) -> Self {
        Self {
            backend,
            config,
            state: Mutex::default(),
        }
    }

    fn state(&self, config: &Arc<Config>) -> MutexGuard<'_, State> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state
            .config
            .as_ref()
            .is_none_or(|known| !Arc::ptr_eq(known, config))
        {
            *state = State {
                config: Some(Arc::clone(config)),
                ..State::default()
            };
        }
        state
    }

    /// Everybody who may and can answer, the best first.
    fn routes<'a>(
        &self,
        config: &'a Arc<Config>,
        request: &Request,
        now: i64,
    ) -> Result<Vec<Route<'a>>, ModelError> {
        let pictures = request
            .messages
            .iter()
            .any(|message| matches!(message, Message::User(_, pictures) if !pictures.is_empty()));
        let mut why_not = ModelError::Off;
        let mut found = Vec::new();
        let state = self.state(config);
        for (name, provider) in &config.intelligence.providers {
            if !provider.enabled {
                continue;
            }
            if !provider.may_get(&request.data) {
                if why_not == ModelError::Off {
                    why_not = ModelError::Withheld;
                }
                continue;
            }
            let account = state.accounts.get(name);
            let used = account
                .filter(|account| account.day == now / DAY)
                .map_or(0, |account| account.requests);
            let left = provider.daily_requests.map_or(1.0, |most| {
                1.0 - (f64::from(used) / f64::from(most.max(1))).min(1.0)
            });
            for model in provider.models() {
                if pictures && !model.pictures || !request.functions.is_empty() && !model.functions
                {
                    if matches!(why_not, ModelError::Off | ModelError::Withheld) {
                        why_not = ModelError::Unable;
                    }
                    continue;
                }
                let seen = state
                    .impressions
                    .get(&(name.clone(), model.id.clone()))
                    .copied()
                    .unwrap_or_default();
                let paused = account.map_or(0, |account| account.paused).max(seen.paused);
                if left <= 0.0 || paused > now {
                    // Whoever is back first decides how long to wait.
                    let wait = if left <= 0.0 { DAY } else { paused - now };
                    let wait = match why_not {
                        ModelError::Limited(known) => wait.min(known),
                        _ => wait,
                    };
                    why_not = if wait > LONGEST_WAIT && !matches!(why_not, ModelError::Limited(_)) {
                        ModelError::Exhausted
                    } else {
                        ModelError::Limited(wait)
                    };
                    continue;
                }
                // Somebody new counts as average, and is so tried in time.
                let speed = 3000.0 / (3000.0 + seen.milliseconds.unwrap_or(3000.0));
                let score = 0.4 * f64::from(model.quality.min(100)) / 100.0
                    + 0.35 * seen.success_at(now)
                    + 0.15 * speed
                    + 0.1 * left;
                let route = Route {
                    name,
                    provider,
                    model,
                };
                found.push((score, route));
            }
        }
        if found.is_empty() {
            return Err(why_not);
        }
        found.sort_by(|(a, _), (b, _)| b.total_cmp(a));
        Ok(found.into_iter().map(|(_, route)| route).collect())
    }

    fn learn(
        &self,
        config: &Arc<Config>,
        route: &Route<'_>,
        result: &Result<Completion, ModelError>,
        milliseconds: f64,
        now: i64,
    ) {
        let mut state = self.state(config);
        let account = state.accounts.entry(route.name.to_owned()).or_default();
        if account.day != now / DAY {
            account.day = now / DAY;
            account.requests = 0;
        }
        account.requests += 1;
        let mut model_paused = 0;
        if let Err(error) = result {
            let paused = match error {
                ModelError::Exhausted => (now / DAY + 1) * DAY,
                ModelError::Limited(seconds) => now + (*seconds).clamp(5, 3600),
                ModelError::Refused => now + 3600,
                // Nothing here may ever cost money. Only a new configuration
                // brings it back.
                ModelError::Unpaid => i64::MAX,
                ModelError::Status(404) => {
                    model_paused = now + 3600;
                    0
                }
                _ => 0,
            };
            account.paused = account.paused.max(paused);
            account.why = Some(error.to_string());
        } else {
            account.why = None;
        }
        let key = (route.name.to_owned(), route.model.id.clone());
        let seen = state.impressions.entry(key).or_default();
        seen.paused = seen.paused.max(model_paused);
        // A used-up allowance or a refused question says nothing about how well
        // somebody works.
        if !matches!(
            result,
            Err(ModelError::Exhausted | ModelError::Limited(_) | ModelError::Blocked)
        ) {
            seen.learn(now, result.is_ok(), result.is_ok().then_some(milliseconds));
        }
    }

    async fn route(&self, request: &Request) -> Result<Completion, ModelError> {
        let config = self.config.get();
        if !config.intelligence.enabled {
            return Err(ModelError::Off);
        }
        let started = tokio::time::Instant::now();
        let mut last = None;
        let routes = self.routes(&config, request, crate::app::now())?;
        let mut given_up = BTreeSet::new();
        let mut attempts = 0;
        let mut left: Vec<&Route<'_>> = routes.iter().collect();
        let mut asked: Vec<(&Route<'_>, tokio::time::Instant)> = Vec::new();
        let mut answers = FuturesUnordered::new();
        let mut hurry = false;
        loop {
            left.retain(|route| !given_up.contains(route.name));
            if (answers.is_empty() || hurry)
                && attempts < ATTEMPTS
                && started.elapsed() <= LAST_START
                // Who is slow already would not be faster the second time.
                && let Some(next) = left
                    .iter()
                    .position(|route| asked.iter().all(|(busy, _)| busy.name != route.name))
            {
                let route = left.remove(next);
                attempts += 1;
                asked.push((route, tokio::time::Instant::now()));
                answers.push(async move {
                    let result = self
                        .backend
                        .ask(route.provider, &route.model, request)
                        .await;
                    (route, result)
                });
            }
            hurry = false;
            let (route, mut result) = tokio::select! {
                answer = answers.next() => match answer {
                    Some(answer) => answer,
                    None => break,
                },
                () = tokio::time::sleep(PATIENCE), if attempts < ATTEMPTS && !left.is_empty() => {
                    hurry = true;
                    continue;
                }
            };
            if result
                .as_ref()
                .is_ok_and(|answer| answer.text.is_empty() && answer.proposals.is_empty())
            {
                result = Err(ModelError::Malformed);
            }
            let Some(at) = asked.iter().position(|(one, _)| std::ptr::eq(*one, route)) else {
                continue;
            };
            let since = |at: tokio::time::Instant| at.elapsed().as_secs_f64() * 1000.0;
            let milliseconds = since(asked.remove(at).1);
            self.learn(&config, route, &result, milliseconds, crate::app::now());
            if result.is_ok() {
                // Whoever was overtaken is slower than they are known to be.
                for (slow, at) in &asked {
                    let unknown = Ok(Completion::default());
                    self.learn(&config, slow, &unknown, since(*at), crate::app::now());
                }
            }
            match result {
                Ok(answer) => {
                    tracing::debug!(
                        provider = route.name,
                        model = route.model.id,
                        milliseconds,
                        "answered"
                    );
                    return Ok(answer);
                }
                Err(error) => {
                    tracing::warn!(provider = route.name, model = route.model.id, %error, "no answer");
                    if error.is_about_the_account() {
                        given_up.insert(route.name);
                    }
                    last = Some(error);
                }
            }
        }
        Err(last.unwrap_or(ModelError::Off))
    }
}

impl<B: Backend> Model for Router<B> {
    fn complete<'a>(&'a self, request: &'a Request) -> Future_<'a, Result<Completion, ModelError>> {
        Box::pin(self.route(request))
    }

    fn report(&self) -> Vec<String> {
        let config = self.config.get();
        let now = crate::app::now();
        let state = self.state(&config);
        let mut lines = Vec::new();
        for (name, provider) in &config.intelligence.providers {
            let account = state.accounts.get(name);
            let used = account
                .filter(|account| account.day == now / DAY)
                .map_or(0, |account| account.requests);
            let condition = match account {
                _ if !provider.enabled => "off".to_owned(),
                Some(account) if account.paused == i64::MAX => {
                    "stopped until the configuration changes".to_owned()
                }
                Some(account) if account.paused > now => format!("paused <t:{}:R>", account.paused),
                _ => "ready".to_owned(),
            };
            let models: Vec<String> = provider
                .models()
                .iter()
                .map(|model| {
                    let seen = state
                        .impressions
                        .get(&(name.clone(), model.id.clone()))
                        .copied()
                        .unwrap_or_default();
                    let time = seen
                        .milliseconds
                        .map_or("not used yet".to_owned(), |time| format!("{time:.0} ms"));
                    format!("{} {:.0}% {time}", model.id, seen.success_at(now) * 100.0)
                })
                .collect();
            let why = account
                .and_then(|account| account.why.as_ref())
                .map(|why| format!(" · last error: {why}"))
                .unwrap_or_default();
            lines.push(format!(
                "AI {name}: {condition} · {used} requests today · {}{why}",
                models.join(", ")
            ));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Data;

    const NOW: i64 = 20_000 * DAY + 100;

    /// Answers with the name of the model, or fails as it was told.
    #[derive(Default)]
    struct Fake {
        fails: Mutex<HashMap<String, ModelError>>,
        slow: Mutex<HashMap<String, Duration>>,
        asked: Mutex<Vec<String>>,
    }

    impl Backend for Fake {
        fn ask<'a>(
            &'a self,
            _: &'a AiProvider,
            model: &'a ServedModel,
            _: &'a Request,
        ) -> Future_<'a, Result<Completion, ModelError>> {
            Box::pin(async {
                self.asked.lock().unwrap().push(model.id.clone());
                let slow = self.slow.lock().unwrap().get(&model.id).copied();
                if let Some(slow) = slow {
                    tokio::time::sleep(slow).await;
                }
                match self.fails.lock().unwrap().get(&model.id) {
                    Some(error) => Err(error.clone()),
                    None => Ok(Completion {
                        text: model.id.clone(),
                        ..Completion::default()
                    }),
                }
            })
        }
    }

    const THREE: &str = "
    good:
      kind: compatible
      base_url: https://good.example/v1
      models: [{id: good, quality: 90, pictures: true}]
      data: [question, others]
    fair:
      kind: compatible
      base_url: https://fair.example/v1
      models: [{id: fair, quality: 60}]
      data: [question, others, direct]
    poor:
      kind: compatible
      base_url: https://poor.example/v1
      models: [{id: poor, quality: 30, functions: false}]
      data: [question]
";

    fn router(providers: &str) -> Router<Fake> {
        let text = format!(
            "bot:\n  token: aaa.bbb.ccc\n  owner_id: 42\nintelligence:\n  enabled: true\n  providers:{providers}"
        );
        let config = Config::parse(&text).unwrap();
        Router::new(Fake::default(), Arc::new(Snapshot::new(config)))
    }

    fn request(data: &[Data]) -> Request {
        Request {
            data: data.iter().copied().collect(),
            ..Request::default()
        }
    }

    fn order(
        router: &Router<Fake>,
        request: &Request,
        now: i64,
    ) -> Result<Vec<String>, ModelError> {
        let config = router.config.get();
        let routes = router.routes(&config, request, now)?;
        Ok(routes.into_iter().map(|route| route.model.id).collect())
    }

    fn fail(router: &Router<Fake>, model: &str, error: ModelError) {
        router
            .backend
            .fails
            .lock()
            .unwrap()
            .insert(model.into(), error);
    }

    #[test]
    fn data_only_goes_where_it_may() {
        let router = router(THREE);
        let may = |data: &[Data]| order(&router, &request(data), NOW);
        assert_eq!(may(&[Data::Question]).unwrap(), ["good", "fair", "poor"]);
        assert_eq!(
            may(&[Data::Question, Data::Others]).unwrap(),
            ["good", "fair"]
        );
        assert_eq!(may(&[Data::Others, Data::Direct]).unwrap(), ["fair"]);
        // Nobody may see it, so nobody gets it.
        assert_eq!(may(&[Data::Knowledge]), Err(ModelError::Withheld));
    }

    #[tokio::test]
    async fn what_is_withheld_is_never_sent_even_if_all_others_fail() {
        let router = router(THREE);
        fail(&router, "good", ModelError::Status(500));
        let result = router
            .complete(&request(&[Data::Others, Data::Direct]))
            .await;
        assert_eq!(result.unwrap().text, "fair");
        fail(&router, "fair", ModelError::Status(500));
        let result = router.complete(&request(&[Data::Direct])).await;
        assert_eq!(result, Err(ModelError::Status(500)));
        let result = router.complete(&request(&[Data::Knowledge])).await;
        assert_eq!(result, Err(ModelError::Withheld));
        assert_eq!(*router.backend.asked.lock().unwrap(), ["fair", "fair"]);
    }

    #[test]
    fn who_cannot_do_it_is_not_asked() {
        let router = router(THREE);
        let mut seeing = request(&[Data::Question]);
        seeing
            .messages
            .push(Message::User("?".into(), vec!["data:".into()]));
        assert_eq!(order(&router, &seeing, NOW).unwrap(), ["good"]);
        let mut acting = request(&[Data::Question]);
        acting.functions.push(super::super::provider::Function {
            name: "ping".into(),
            description: String::new(),
            parameters: serde_json::Value::Null,
        });
        assert_eq!(order(&router, &acting, NOW).unwrap(), ["good", "fair"]);
        seeing.data = [Data::Direct].into();
        assert_eq!(order(&router, &seeing, NOW), Err(ModelError::Unable));
    }

    #[tokio::test]
    async fn somebody_else_answers_when_the_allowance_is_used_up() {
        let router = router(THREE);
        for error in [
            ModelError::Exhausted,
            ModelError::Limited(60),
            ModelError::Refused,
            ModelError::Unpaid,
        ] {
            *router.state.lock().unwrap() = State::default();
            router.backend.asked.lock().unwrap().clear();
            fail(&router, "good", error);
            for _ in 0..2 {
                let answer = router.complete(&request(&[Data::Question])).await.unwrap();
                assert_eq!(answer.text, "fair");
            }
            // The second time it is not even tried.
            assert_eq!(
                *router.backend.asked.lock().unwrap(),
                ["good", "fair", "fair"]
            );
        }
    }

    #[test]
    fn pauses_end_but_not_for_who_wants_money() {
        let router = router(THREE);
        let config = router.config.get();
        let question = request(&[Data::Question]);
        let route = |name: &str| {
            router
                .routes(&config, &question, NOW)
                .unwrap()
                .into_iter()
                .find(|route| route.name == name)
                .unwrap()
        };
        let (good, fair) = (route("good"), route("fair"));
        router.learn(&config, &good, &Err(ModelError::Exhausted), 1.0, NOW);
        router.learn(&config, &fair, &Err(ModelError::Unpaid), 1.0, NOW);
        assert_eq!(order(&router, &question, NOW + 5).unwrap(), ["poor"]);
        let tomorrow = order(&router, &question, NOW + DAY).unwrap();
        assert_eq!(tomorrow, ["good", "poor"]);
        // A new configuration is a new beginning.
        router.config.set((*config).clone());
        assert_eq!(order(&router, &question, NOW).unwrap().len(), 3);
    }

    #[test]
    fn a_short_pause_is_not_called_the_end_of_the_day() {
        let router = router(THREE);
        let config = router.config.get();
        let seen = request(&[Data::Direct]);
        let fair = router.routes(&config, &seen, NOW).unwrap().remove(0);
        router.learn(&config, &fair, &Err(ModelError::Limited(60)), 1.0, NOW);
        assert_eq!(
            order(&router, &seen, NOW + 10),
            Err(ModelError::Limited(50))
        );
        router.learn(&config, &fair, &Err(ModelError::Exhausted), 1.0, NOW);
        assert_eq!(order(&router, &seen, NOW + 10), Err(ModelError::Exhausted));
    }

    #[test]
    fn failures_and_slowness_cost_the_first_place_for_a_while() {
        let router = router(THREE);
        let config = router.config.get();
        let question = request(&[Data::Question]);
        let good = router
            .routes(&config, &question, NOW)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        for _ in 0..3 {
            router.learn(&config, &good, &Err(ModelError::Status(500)), 1.0, NOW);
        }
        assert_eq!(order(&router, &question, NOW).unwrap()[0], "fair");
        assert_eq!(order(&router, &question, NOW + 7200).unwrap()[0], "good");
    }

    #[test]
    fn a_daily_limit_is_kept() {
        let router = router(&THREE.replace(
            "      data: [question]\n",
            "      data: [question, knowledge]\n      daily_requests: 2\n",
        ));
        let config = router.config.get();
        let wanted = request(&[Data::Knowledge]);
        for _ in 0..2 {
            let routes = router.routes(&config, &wanted, NOW).unwrap();
            router.learn(&config, &routes[0], &Ok(Completion::default()), 9.0, NOW);
        }
        assert_eq!(order(&router, &wanted, NOW), Err(ModelError::Exhausted));
        assert_eq!(order(&router, &wanted, NOW + DAY).unwrap(), ["poor"]);
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_waits_for_one_who_is_slow() {
        let router = router(THREE);
        let slow = |seconds| {
            let mut slow = router.backend.slow.lock().unwrap();
            slow.insert("good".into(), Duration::from_secs(seconds));
        };
        let question = request(&[Data::Question]);
        slow(4);
        assert_eq!(router.complete(&question).await.unwrap().text, "good");
        assert_eq!(*router.backend.asked.lock().unwrap(), ["good"]);
        slow(30);
        let started = tokio::time::Instant::now();
        assert_eq!(router.complete(&question).await.unwrap().text, "fair");
        assert_eq!(started.elapsed(), PATIENCE);
        // What is withheld from the others is worth waiting for.
        slow(0);
        let fair = ("fair".to_owned(), Duration::from_secs(20));
        router.backend.slow.lock().unwrap().extend([fair]);
        let answer = router.complete(&request(&[Data::Direct])).await;
        assert_eq!(answer.unwrap().text, "fair");
    }

    #[tokio::test]
    async fn an_empty_answer_is_none() {
        let router = router(THREE);
        fail(&router, "good", ModelError::Malformed);
        let answer = router.complete(&request(&[Data::Question])).await.unwrap();
        assert_eq!(answer.text, "fair");
        assert!(
            router.report()[1].contains("good: ready"),
            "{:?}",
            router.report()
        );
    }
}
