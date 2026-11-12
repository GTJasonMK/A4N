//! Outbound model traffic: explicit origins, checked DNS and credential-safe redirects.
use a4n_domain::{ProviderError, provider_access::ProviderExecutionIdentity};
use reqwest::{
    Client, Method, RequestBuilder, Url,
    dns::{Addrs, Name, Resolve, Resolving},
};
use std::{
    collections::VecDeque,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

const MAX_CLIENT_PROFILES: usize = 16;
type ClientProfile = (String, bool, u64, u64, bool);
static CLIENTS: Mutex<VecDeque<(ClientProfile, Client)>> = Mutex::new(VecDeque::new());

#[derive(Clone, Debug)]
struct Policy {
    origin: String,
    host: String,
    internal: bool,
}

#[derive(Clone)]
pub struct ProviderHttpClient {
    client: Client,
    policy: Arc<Policy>,
}

fn config_error(message: &str) -> ProviderError {
    ProviderError::Configuration(message.into())
}

impl ProviderHttpClient {
    pub fn new(
        identity: &ProviderExecutionIdentity,
        base_url: &str,
        read_timeout_secs: u64,
        connect_timeout_secs: u64,
        http1_only: bool,
    ) -> Result<Self, ProviderError> {
        identity
            .validate_for(identity.adapter.modality())
            .map_err(ProviderError::Configuration)?;
        let url = parse_url(base_url)?;
        let origin = url.origin().ascii_serialization();
        let internal = identity
            .trusted_internal_origin
            .as_ref()
            .map(|value| parse_url(value).map(|trusted| trusted.origin() == url.origin()))
            .transpose()?
            .unwrap_or(false);
        let policy = Arc::new(Policy {
            origin: origin.clone(),
            host: url
                .host_str()
                .ok_or_else(|| config_error("API 地址缺少主机"))?
                .into(),
            internal,
        });
        policy.validate_url(&url, true)?;
        let profile = (
            origin,
            internal,
            read_timeout_secs,
            connect_timeout_secs,
            http1_only,
        );
        if let Some((_, client)) = CLIENTS
            .lock()
            .map_err(|_| config_error("模型 HTTP 连接池不可用"))?
            .iter()
            .find(|(key, _)| key == &profile)
        {
            return Ok(Self {
                client: client.clone(),
                policy,
            });
        }
        let redirect_policy = Arc::clone(&policy);
        let builder = Client::builder()
            .no_proxy()
            .dns_resolver(Arc::clone(&policy))
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                if attempt.previous().len() >= 5 {
                    return attempt.error("模型接口重定向次数超过限制");
                }
                if attempt
                    .previous()
                    .last()
                    .is_none_or(|previous| previous.origin() != attempt.url().origin())
                {
                    return attempt.error("模型接口重定向不能更换主机、端口或协议");
                }
                match redirect_policy.validate_url(attempt.url(), false) {
                    Ok(()) => attempt.follow(),
                    Err(error) => attempt.error(error.to_string()),
                }
            }))
            .connect_timeout(Duration::from_secs(connect_timeout_secs))
            .read_timeout(Duration::from_secs(read_timeout_secs));
        let builder = if http1_only {
            builder.http1_only()
        } else {
            builder
        };
        let client = builder
            .build()
            .map_err(|_| config_error("无法创建模型 HTTP 客户端"))?;
        let mut clients = CLIENTS
            .lock()
            .map_err(|_| config_error("模型 HTTP 连接池不可用"))?;
        if clients.len() >= MAX_CLIENT_PROFILES {
            clients.pop_front();
        }
        clients.push_back((profile, client.clone()));
        Ok(Self { client, policy })
    }

    pub fn into_inner(self) -> Client {
        self.client
    }

    pub fn request(&self, method: Method, url: &str) -> Result<RequestBuilder, ProviderError> {
        let url = parse_url(url)?;
        self.policy.validate_url(&url, true)?;
        Ok(self.client.request(method, url))
    }
    pub fn get(&self, url: &str) -> Result<RequestBuilder, ProviderError> {
        self.request(Method::GET, url)
    }
    pub fn post(&self, url: &str) -> Result<RequestBuilder, ProviderError> {
        self.request(Method::POST, url)
    }
    pub fn delete(&self, url: &str) -> Result<RequestBuilder, ProviderError> {
        self.request(Method::DELETE, url)
    }
    pub fn download_get(
        &self,
        url: &str,
        authenticated: bool,
    ) -> Result<RequestBuilder, ProviderError> {
        let url = parse_url(url)?;
        self.policy.validate_url(&url, authenticated)?;
        Ok(self.client.get(url))
    }
}

fn parse_url(value: &str) -> Result<Url, ProviderError> {
    let url = Url::parse(value).map_err(|_| config_error("模型接口 URL 无效"))?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(config_error(
            "模型接口必须使用无用户信息和片段的 HTTP(S) 地址",
        ));
    }
    Ok(url)
}

impl Policy {
    fn validate_url(&self, url: &Url, authenticated: bool) -> Result<(), ProviderError> {
        let same_origin = url.origin().ascii_serialization() == self.origin;
        if authenticated && !same_origin {
            return Err(config_error(
                "携带模型凭证的请求不能发送到其他主机、端口或协议",
            ));
        }
        let host = url
            .host_str()
            .ok_or_else(|| config_error("模型接口缺少主机"))?;
        if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
            validate_ip(ip, self.internal && same_origin)?;
        }
        Ok(())
    }
}

impl Resolve for Policy {
    fn resolve(&self, name: Name) -> Resolving {
        let internal = self.internal
            && name
                .as_str()
                .eq_ignore_ascii_case(self.host.trim_matches(['[', ']']));
        Box::pin(async move {
            let addresses: Vec<_> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if addresses.is_empty() {
                return Err(std::io::Error::other("模型接口 DNS 没有返回地址").into());
            }
            for address in &addresses {
                validate_ip(address.ip(), internal)
                    .map_err(|error| std::io::Error::other(error.to_string()))?;
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

fn validate_ip(ip: IpAddr, internal: bool) -> Result<(), ProviderError> {
    if let IpAddr::V6(ip) = ip {
        if let Some(mapped) = ip.to_ipv4_mapped() {
            return validate_ip(IpAddr::V4(mapped), internal);
        }
    }
    let public = match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            if ip.is_link_local() || ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast() {
                return Err(config_error("禁止访问链路本地、元数据、未指定或组播地址"));
            }
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_documentation()
                && a != 0
                && a < 224
                && !(a == 100 && (64..=127).contains(&b))
                && !(a == 198 && (18..=19).contains(&b))
                && !(a == 192 && b == 0 && c == 0)
        }
        IpAddr::V6(ip) => {
            if ip.is_unicast_link_local() || ip.is_unspecified() || ip.is_multicast() {
                return Err(config_error("禁止访问链路本地、元数据、未指定或组播地址"));
            }
            let segments = ip.segments();
            segments[0] & 0xe000 == 0x2000 && !(segments[0] == 0x2001 && segments[1] == 0x0db8)
        }
    };
    let private = match ip {
        IpAddr::V4(ip) => {
            ip.is_private()
                || ip.is_loopback()
                || ip.octets()[0] == 100 && (64..=127).contains(&ip.octets()[1])
        }
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_loopback(),
    };
    if !public && !(internal && private) {
        return Err(config_error(
            "API 地址指向内网或保留地址，需要管理员为该服务授权明确的内网地址",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn identity(origin: Option<String>) -> ProviderExecutionIdentity {
        ProviderExecutionIdentity {
            owner_user_id: None,
            provider_id: "test".into(),
            service_id: "chat".into(),
            provider_revision: 1,
            adapter: a4n_domain::provider_access::ModelAdapter::LlmChatCompletions,
            api_key_required: false,
            connection_id: Some(1),
            connection_version: Some(1),
            limits: Default::default(),
            text_options: Default::default(),
            trusted_internal_origin: origin,
        }
    }

    async fn server(response: String) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        let task = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = [0; 4096];
                socket.read(&mut bytes).await.unwrap();
                count.fetch_add(1, Ordering::SeqCst);
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        (address, calls, task)
    }

    #[tokio::test]
    async fn private_dns_is_rejected_by_the_actual_connector() {
        let (origin, calls, task) =
            server("HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into())
                .await;
        let url = origin.replace("127.0.0.1", "localhost");
        let client = ProviderHttpClient::new(&identity(None), &url, 2, 2, false).unwrap();
        assert!(client.get(&url).unwrap().send().await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(ProviderHttpClient::new(&identity(None), &origin, 2, 2, false).is_err());
        let client =
            ProviderHttpClient::new(&identity(Some(origin.clone())), &origin, 2, 2, false).unwrap();
        assert!(
            client
                .get(&origin)
                .unwrap()
                .send()
                .await
                .unwrap()
                .status()
                .is_success()
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        task.abort();
    }

    #[tokio::test]
    async fn credential_bearing_redirects_never_reach_another_origin() {
        let (destination, calls, destination_task) =
            server("HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into())
                .await;
        let (origin, source_calls, source_task) = server(format!("HTTP/1.1 302 Found\r\nLocation: {destination}/credentials\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")).await;
        let client =
            ProviderHttpClient::new(&identity(Some(origin.clone())), &origin, 2, 2, false).unwrap();
        let error = client
            .get(&origin)
            .unwrap()
            .bearer_auth("synthetic-network-key")
            .send()
            .await
            .unwrap_err();
        assert!(error.is_redirect());
        assert_eq!(source_calls.load(Ordering::SeqCst), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        source_task.abort();
        destination_task.abort();
    }

    #[test]
    fn address_rules_cover_private_mapped_ipv6_and_metadata_without_network_io() {
        for address in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.0.1",
            "100.64.0.1",
            "::1",
            "fd00::1",
            "::ffff:127.0.0.1",
        ] {
            let ip = address.parse().unwrap();
            assert!(validate_ip(ip, false).is_err(), "{address}");
            assert!(validate_ip(ip, true).is_ok(), "{address}");
        }
        for address in [
            "169.254.169.254",
            "0.0.0.0",
            "224.0.0.1",
            "192.0.2.1",
            "240.0.0.1",
            "fe80::1",
            "::",
            "ff02::1",
        ] {
            assert!(
                validate_ip(address.parse().unwrap(), true).is_err(),
                "{address}"
            );
        }
        for address in ["8.8.8.8", "1.1.1.1", "2606:4700:4700::1111"] {
            assert!(validate_ip(address.parse().unwrap(), false).is_ok());
        }
    }
    #[test]
    fn credentials_and_internal_access_stay_with_the_declared_origin() {
        let policy = Policy {
            origin: "http://127.0.0.1:9000".into(),
            host: "127.0.0.1".into(),
            internal: true,
        };
        assert!(
            policy
                .validate_url(&parse_url("http://127.0.0.1:9000/jobs/1").unwrap(), true)
                .is_ok()
        );
        for url in [
            "http://127.0.0.1:9001/result",
            "http://169.254.169.254/result",
            "https://1.1.1.1/result",
        ] {
            assert!(policy.validate_url(&parse_url(url).unwrap(), true).is_err());
        }
        assert!(
            policy
                .validate_url(&parse_url("https://1.1.1.1/result").unwrap(), false)
                .is_ok()
        );
        assert!(parse_url("file:///etc/passwd").is_err());
        assert!(parse_url("https://user:secret@example.test").is_err());
    }
}
