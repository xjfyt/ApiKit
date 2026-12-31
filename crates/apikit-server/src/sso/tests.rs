//! Synthetic discovery service and ID tokens. These tests never contact an IdP.
use super::*;
use openidconnect::{
    AccessToken,
    core::{CoreHmacKey, CoreIdToken, CoreJwsSigningAlgorithm},
};
use serde_json::{Value, json};
use url::form_urlencoded;

const ORIGIN: &str = "https://api.example";
const ISSUER: &str = "https://issuer.example/tenant";
const CLIENT: &str = "test";
const SYNTHETIC: &str = "only-for-synthetic-oidc-unit-tests";

fn configured(origin: &str, issuer: &str) -> Result<Sso, String> {
    Sso::configure(origin, issuer.into(), CLIENT.into(), SYNTHETIC.into())
}

fn provider() -> Arc<Provider> {
    configured(ORIGIN, ISSUER).unwrap().0.unwrap()
}

async fn discovery(request: HttpRequest) -> io::Result<HttpResponse> {
    assert_eq!(request.method(), http::Method::GET);
    match request.uri().path() {
        "/tenant/.well-known/openid-configuration" => respond(json!({
            "issuer": ISSUER,
            "authorization_endpoint": "https://issuer.example/login",
            "token_endpoint": "https://issuer.example/token",
            "jwks_uri": "https://issuer.example/keys",
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["HS256"]
        })),
        "/keys" => respond(json!({"keys": []})),
        path => panic!("unexpected provider request {path}"),
    }
}

fn respond(value: Value) -> io::Result<HttpResponse> {
    http::Response::builder()
        .header("Content-Type", "application/json")
        .body(serde_json::to_vec(&value)?)
        .map_err(io::Error::other)
}

type Query = HashMap<String, String>;

async fn begin(provider: &Provider) -> (Query, String) {
    let (url, binding) = provider.start(&discovery).await.unwrap();
    assert!(!url.contains(SYNTHETIC));
    assert!(!url.contains(&binding));
    let url = Url::parse(&url).unwrap();
    let query: Query = url.query_pairs().into_owned().collect();
    assert_eq!(query["client_id"], CLIENT);
    assert_eq!(query["response_type"], "code");
    assert_eq!(query["scope"], "openid profile email");
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(
        query["redirect_uri"],
        "https://api.example/auth/oidc/callback"
    );
    assert_ne!(query["state"], query["nonce"]);
    (query, binding)
}

fn token_response(query: &Query, overrides: Value, key: &str) -> Value {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut claims = json!({
        "iss": ISSUER, "sub": "subject-1", "aud": CLIENT,
        "nonce": query["nonce"], "iat": now, "exp": now + 120,
        "name": "示例成员", "email": "demo@example.test", "email_verified": true,
    });
    claims
        .as_object_mut()
        .unwrap()
        .extend(overrides.as_object().unwrap().clone());
    let token = CoreIdToken::new(
        serde_json::from_value(claims).unwrap(),
        &CoreHmacKey::new(key),
        CoreJwsSigningAlgorithm::HmacSha256,
        Some(&AccessToken::new("sample".into())),
        None,
    )
    .unwrap();
    json!({"id_token":token,"access_token":"sample","token_type":"Bearer"})
}

#[tokio::test]
async fn explicit_configuration_only() {
    let disabled = Sso::configure(ORIGIN, "".into(), "".into(), "".into()).unwrap();
    assert!(!disabled.enabled());
    assert_eq!(disabled.start().await.unwrap_err(), DISABLED);
    assert!(Sso::configure(ORIGIN, ISSUER.into(), CLIENT.into(), "".into()).is_err());
    assert!(configured(ORIGIN, "http://issuer.example").is_err());
    assert!(configured(ORIGIN, "https://issuer.example?tenant=1").is_err());
    assert!(configured("http://api.example", ISSUER).is_err());
    assert!(configured("https://api.example/path", ISSUER).is_err());
    assert!(
        configured("http://127.0.0.1:8787", ISSUER)
            .unwrap()
            .enabled()
    );
}

#[tokio::test]
async fn authorization_is_browser_bound_and_single_use() {
    let provider = provider();
    let (query, cookie) = begin(&provider).await;
    let state = &query["state"];
    let response = token_response(&query, json!({}), SYNTHETIC);
    let exchange = |request: HttpRequest| {
        assert_eq!(request.uri(), "https://issuer.example/token");
        assert_eq!(request.method(), http::Method::POST);
        assert!(request.headers().contains_key("Authorization"));
        let body: Query = form_urlencoded::parse(request.body())
            .into_owned()
            .collect();
        assert_eq!(body["code"], "sample-code");
        assert_eq!(body["redirect_uri"], query["redirect_uri"]);
        let challenge = PkceCodeChallenge::from_code_verifier_sha256(&PkceCodeVerifier::new(
            body["code_verifier"].clone(),
        ));
        assert_eq!(challenge.as_str(), query["code_challenge"]);
        std::future::ready(respond(response.clone()))
    };
    assert!(
        provider
            .callback(&discovery, "unrelated", state, "code")
            .await
            .is_err()
    );
    assert!(
        provider
            .callback(&discovery, &cookie, "unrelated", "code")
            .await
            .is_err()
    );
    let identity = provider
        .callback(&exchange, &cookie, state, "sample-code")
        .await
        .unwrap();
    assert_eq!(identity.issuer, ISSUER);
    assert_eq!(identity.subject, "subject-1");
    assert_eq!(identity.name, "示例成员");
    assert_eq!(identity.email.as_deref(), Some("demo@example.test"));
    assert!(
        provider
            .callback(&discovery, &cookie, state, "replay")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn expiration_and_denial_consume_the_transaction() {
    let provider = provider();
    let (query, cookie) = begin(&provider).await;
    let state = &query["state"];
    provider
        .pending
        .lock()
        .await
        .values_mut()
        .next()
        .unwrap()
        .created -= LIFETIME;
    assert!(
        provider
            .callback(&discovery, &cookie, state, "code")
            .await
            .is_err()
    );
    assert!(provider.pending.lock().await.is_empty());
    let (query, cookie) = begin(&provider).await;
    assert!(
        provider
            .callback(&discovery, &cookie, &query["state"], "")
            .await
            .is_err()
    );
    assert!(provider.pending.lock().await.is_empty());
}

#[tokio::test]
async fn rejects_invalid_signed_identity_and_never_returns_unverified_email() {
    let provider = provider();
    for overrides in [
        json!({"iss":"https://other.example"}),
        json!({"aud":"another-client"}),
        json!({"azp":"another-client"}),
        json!({"nonce":"unrelated"}),
        json!({"exp": 1000}),
        json!({"sub":""}),
        json!({ "iat": 4102444800_i64 }),
    ] {
        let (query, cookie) = begin(&provider).await;
        let response = token_response(&query, overrides, SYNTHETIC);
        let exchange = |_| std::future::ready(respond(response.clone()));
        assert!(
            provider
                .callback(&exchange, &cookie, &query["state"], "code")
                .await
                .is_err()
        );
        assert!(provider.pending.lock().await.is_empty());
    }

    let (query, cookie) = begin(&provider).await;
    let response = token_response(&query, json!({}), "different-synthetic-signing-key");
    let exchange = |_| std::future::ready(respond(response.clone()));
    assert!(
        provider
            .callback(&exchange, &cookie, &query["state"], "code")
            .await
            .is_err()
    );

    let (query, cookie) = begin(&provider).await;
    let mut response = token_response(&query, json!({}), SYNTHETIC);
    response["access_token"] = json!("unrelated");
    let exchange = |_| std::future::ready(respond(response.clone()));
    assert!(
        provider
            .callback(&exchange, &cookie, &query["state"], "code")
            .await
            .is_err()
    );

    let (query, cookie) = begin(&provider).await;
    let response = token_response(&query, json!({"email_verified":false}), SYNTHETIC);
    let exchange = |_| std::future::ready(respond(response.clone()));
    let identity = provider
        .callback(&exchange, &cookie, &query["state"], "code")
        .await
        .unwrap();
    assert!(identity.email.is_none());
}

#[tokio::test]
async fn only_discover_the_configured_issuer_over_https() {
    for (field, value) in [
        ("issuer", json!("https://other.example")),
        (
            "authorization_endpoint",
            json!("http://issuer.example/login"),
        ),
        ("token_endpoint", json!("http://issuer.example/token")),
        (
            "token_endpoint_auth_methods_supported",
            json!(["private_key_jwt"]),
        ),
    ] {
        let fetch = |request| {
            let value = value.clone();
            async move {
                let response = discovery(request).await?;
                let mut metadata: Value = serde_json::from_slice(response.body())?;
                if metadata.get("issuer").is_some() {
                    metadata[field] = value;
                }
                respond(metadata)
            }
        };
        let provider = provider();
        assert!(provider.start(&fetch).await.is_err());
        assert!(provider.pending.lock().await.is_empty());
    }
}

#[tokio::test]
async fn duplicate_callbacks_only_finish_once() {
    let provider = provider();
    let (query, cookie) = begin(&provider).await;
    let response = token_response(&query, json!({}), SYNTHETIC);
    let exchange = |_| {
        let response = response.clone();
        async move {
            tokio::task::yield_now().await;
            respond(response)
        }
    };
    let (first, second) = tokio::join!(
        provider.callback(&exchange, &cookie, &query["state"], "code"),
        provider.callback(&exchange, &cookie, &query["state"], "code"),
    );
    assert_ne!(first.is_ok(), second.is_ok());
}
