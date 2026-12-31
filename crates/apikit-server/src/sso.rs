//! Optional OIDC authorization-code login. Only the configured issuer is trusted.
//! Nothing from a callback can choose a provider, a redirect URL or a local account.

use std::{
    collections::HashMap,
    env, io,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use openidconnect::{
    AccessTokenHash, AsyncHttpClient, AuthType, AuthorizationCode, ClientId, ClientSecret,
    CsrfToken, EndpointMaybeSet, EndpointNotSet, EndpointSet, HttpRequest, HttpResponse, IssuerUrl,
    JsonWebKey, JwsSigningAlgorithm, Nonce, OAuth2TokenResponse, PkceCodeChallenge,
    PkceCodeVerifier, RedirectUrl, Scope, TokenResponse,
    core::{
        CoreAuthenticationFlow, CoreClient, CoreClientAuthMethod, CoreJsonWebKey,
        CoreProviderMetadata,
    },
    http, reqwest,
};
use tokio::sync::Mutex;
use url::{Host, Url};

const LIFETIME: Duration = Duration::from_secs(300);
const MAX_PENDING: usize = 256;
const INVALID_CALLBACK: &str = "登录已失效，请重新发起单点登录";
const INVALID_TOKEN: &str = "单点登录身份验证失败";
const DISABLED: &str = "服务端未配置 OIDC 单点登录";

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

/// The issuer and subject together are the only stable account identifier.
pub(crate) struct Identity {
    pub issuer: String,
    pub subject: String,
    /// Display data only. Omitted if the provider did not verify the email.
    pub email: Option<String>,
    pub name: String,
}

struct Pending {
    created: Instant,
    nonce: Nonce,
    verifier: PkceCodeVerifier,
    client: Arc<Client>,
}

struct Provider {
    issuer: IssuerUrl,
    id: ClientId,
    secret: ClientSecret,
    redirect: RedirectUrl,
    http: reqwest::Client,
    metadata: Mutex<Option<(Instant, Arc<Client>)>>,
    // Index by both the state in the URL and an independent HttpOnly cookie.
    pending: Mutex<HashMap<(String, String), Pending>>,
}

/// Disabled unless the server operator configures all three OIDC variables.
#[derive(Clone, Default)]
pub(crate) struct Sso(Option<Arc<Provider>>);

impl Sso {
    pub(crate) fn from_env(public_origin: &str) -> Result<Self, String> {
        let read = |name| match env::var(name) {
            Ok(value) => Ok(value),
            Err(env::VarError::NotPresent) => Ok(String::new()),
            Err(env::VarError::NotUnicode(_)) => Err(format!("{name} 不是有效的 UTF-8")),
        };
        Self::configure(
            public_origin,
            read("APIKIT_OIDC_ISSUER")?,
            read("APIKIT_OIDC_CLIENT_ID")?,
            read("APIKIT_OIDC_CLIENT_SECRET")?,
        )
    }

    fn configure(origin: &str, issuer: String, id: String, secret: String) -> Result<Self, String> {
        let fields = [issuer.as_str(), id.as_str(), secret.as_str()];
        if fields.iter().all(|value| value.is_empty()) {
            return Ok(Self::default());
        }
        if fields
            .iter()
            .any(|value| value.trim().is_empty() || value.trim() != *value)
        {
            return Err("请完整配置 APIKIT_OIDC_ISSUER、APIKIT_OIDC_CLIENT_ID 和 APIKIT_OIDC_CLIENT_SECRET，且首尾不能含空白".into());
        }

        let issuer_error = "APIKIT_OIDC_ISSUER 必须是无查询参数和片段的 HTTPS 地址";
        let issuer = IssuerUrl::new(issuer).map_err(|_| issuer_error)?;
        if !secure_endpoint(issuer.url()) || issuer.url().query().is_some() {
            return Err(issuer_error.into());
        }

        let origin_error = "OIDC 需要 HTTPS 服务根地址，回环地址可使用 HTTP";
        let public = Url::parse(origin).map_err(|_| origin_error)?;
        let local = match public.host() {
            Some(Host::Domain("localhost")) => true,
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            _ => false,
        };
        if !(public.scheme() == "https" || (local && public.scheme() == "http"))
            || public.path() != "/"
            || public.query().is_some()
            || public.fragment().is_some()
            || !public.username().is_empty()
            || public.password().is_some()
        {
            return Err(origin_error.into());
        }
        let redirect = RedirectUrl::new(format!("{}auth/oidc/callback", public.as_str()))
            .map_err(|_| origin_error)?;
        let http = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| "无法创建 OIDC 客户端")?;
        Ok(Self(Some(Arc::new(Provider {
            issuer,
            id: ClientId::new(id),
            secret: ClientSecret::new(secret),
            redirect,
            http,
            metadata: Mutex::default(),
            pending: Mutex::default(),
        }))))
    }

    pub(crate) fn enabled(&self) -> bool {
        self.0.is_some()
    }

    /// Returns a provider URL and a short-lived binding for the browser cookie.
    pub(crate) async fn start(&self) -> Result<(String, String), String> {
        let provider = self.0.as_ref().ok_or(DISABLED)?;
        provider
            .start(&|request| provider.clone().request(request))
            .await
    }

    pub(crate) async fn callback(
        &self,
        binding: &str,
        state: &str,
        code: &str,
    ) -> Result<Identity, String> {
        let provider = self.0.as_ref().ok_or(DISABLED)?;
        provider
            .callback(
                &|request| provider.clone().request(request),
                binding,
                state,
                code,
            )
            .await
    }
}

fn secure_endpoint(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

impl Provider {
    // Apply the same transport constraints to discovery, JWKS and token responses.
    async fn request(self: Arc<Self>, request: HttpRequest) -> io::Result<HttpResponse> {
        let request = reqwest::Request::try_from(request).map_err(io::Error::other)?;
        if !secure_endpoint(request.url()) {
            return Err(io::Error::other("OIDC 端点无效"));
        }
        let mut response = self.http.execute(request).await.map_err(io::Error::other)?;
        let mut builder = http::Response::builder().status(response.status());
        if let Some(content_type) = response.headers().get(http::header::CONTENT_TYPE) {
            builder = builder.header(http::header::CONTENT_TYPE, content_type);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(io::Error::other)? {
            if body.len() + chunk.len() > 1024 * 1024 {
                return Err(io::Error::other("OIDC 响应过大"));
            }
            body.extend_from_slice(&chunk);
        }
        builder.body(body).map_err(io::Error::other)
    }

    async fn client(&self, http: &impl for<'a> AsyncHttpClient<'a>) -> Result<Arc<Client>, String> {
        // Serialize the initial discovery and periodic key refresh, not token exchanges.
        let mut cache = self.metadata.lock().await;
        if let Some((created, client)) = cache.as_ref()
            && created.elapsed() < LIFETIME
        {
            return Ok(client.clone());
        }
        let metadata = CoreProviderMetadata::discover_async(self.issuer.clone(), http)
            .await
            .map_err(|_| "无法获取 OIDC 服务配置，请检查发行方地址和证书")?;
        if !secure_endpoint(metadata.authorization_endpoint().url())
            || !metadata
                .token_endpoint()
                .is_some_and(|url| secure_endpoint(url.url()))
            || !secure_endpoint(metadata.jwks_uri().url())
        {
            return Err("OIDC 服务未提供有效的 HTTPS 端点".into());
        }
        let auth = match metadata.token_endpoint_auth_methods_supported() {
            Some(methods) if !methods.contains(&CoreClientAuthMethod::ClientSecretBasic) => {
                if !methods.contains(&CoreClientAuthMethod::ClientSecretPost) {
                    return Err("OIDC 服务不支持客户端密钥认证".into());
                }
                AuthType::RequestBody
            }
            _ => AuthType::BasicAuth,
        };
        let client = Arc::new(
            CoreClient::from_provider_metadata(
                metadata,
                self.id.clone(),
                Some(self.secret.clone()),
            )
            .set_redirect_uri(self.redirect.clone())
            .set_auth_type(auth),
        );
        *cache = Some((Instant::now(), client.clone()));
        Ok(client)
    }

    async fn start(
        &self,
        http: &impl for<'a> AsyncHttpClient<'a>,
    ) -> Result<(String, String), String> {
        let client = self.client(http).await?;
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state, nonce) = client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .add_scope(Scope::new("profile".into()))
            .add_scope(Scope::new("email".into()))
            .set_pkce_challenge(challenge)
            .url();
        let binding = CsrfToken::new_random().secret().clone();
        let mut pending = self.pending.lock().await;
        pending.retain(|_, login| login.created.elapsed() < LIFETIME);
        if pending.len() >= MAX_PENDING {
            return Err("待完成的单点登录过多，请稍后重试".into());
        }
        pending.insert(
            (state.secret().clone(), binding.clone()),
            Pending {
                created: Instant::now(),
                nonce,
                verifier,
                client,
            },
        );
        Ok((url.into(), binding))
    }

    async fn callback(
        &self,
        http: &impl for<'a> AsyncHttpClient<'a>,
        binding: &str,
        state: &str,
        code: &str,
    ) -> Result<Identity, String> {
        // Consume before exchanging the code, including denials and failed exchanges.
        let login = self
            .pending
            .lock()
            .await
            .remove(&(state.into(), binding.into()))
            .filter(|login| login.created.elapsed() < LIFETIME)
            .ok_or(INVALID_CALLBACK)?;
        if code.is_empty() {
            return Err("单点登录已取消或未获授权".into());
        }
        let response = login
            .client
            .exchange_code(AuthorizationCode::new(code.to_owned()))
            .map_err(|_| INVALID_TOKEN)?
            .set_pkce_verifier(login.verifier)
            .request_async(http)
            .await
            .map_err(|_| "单点登录授权失败，请重新登录")?;
        let token = response.id_token().ok_or(INVALID_TOKEN)?;
        let verifier = login.client.id_token_verifier();
        let claims = token
            .claims(&verifier, &login.nonce)
            .map_err(|_| INVALID_TOKEN)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| INVALID_TOKEN)?
            .as_secs() as i64;
        if claims
            .authorized_party()
            .is_some_and(|party| party != &self.id)
            || (claims.audiences().len() > 1 && claims.authorized_party().is_none())
            || claims.issue_time().timestamp() > now + 60
            || claims.issue_time() >= claims.expiration()
            || claims.subject().trim().is_empty()
            || claims.subject().len() > 255
            || claims.subject().chars().any(char::is_control)
        {
            return Err(INVALID_TOKEN.into());
        }
        if let Some(expected) = claims.access_token_hash() {
            let alg = token.signing_alg().map_err(|_| INVALID_TOKEN)?;
            let symmetric;
            let key = if alg.uses_shared_secret() {
                symmetric = CoreJsonWebKey::new_symmetric(self.secret.secret().as_bytes().to_vec());
                &symmetric
            } else {
                token.signing_key(&verifier).map_err(|_| INVALID_TOKEN)?
            };
            let actual = AccessTokenHash::from_token(response.access_token(), alg, key)
                .map_err(|_| INVALID_TOKEN)?;
            if &actual != expected {
                return Err(INVALID_TOKEN.into());
            }
        }

        let email = claims
            .email()
            .filter(|_| claims.email_verified() == Some(true))
            .map(|address| address.as_str().to_owned());
        let name = claims
            .name()
            .and_then(|names| names.get(None))
            .map(|name| name.as_str())
            .or_else(|| claims.preferred_username().map(|name| name.as_str()))
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(claims.subject().as_str());
        Ok(Identity {
            issuer: claims.issuer().as_str().into(),
            subject: claims.subject().as_str().into(),
            email,
            name: name.chars().filter(|c| !c.is_control()).take(64).collect(),
        })
    }
}

#[cfg(test)]
mod tests;
