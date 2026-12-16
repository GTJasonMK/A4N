use std::future::Future;

use a4n_worker_contract::WORKER_STREAM_PROTOCOL;
use axum::{
    extract::Request,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures::{Sink, SinkExt};
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio_util::codec::{Framed, LengthDelimitedCodec};

pub fn worker_frames<T: AsyncRead + AsyncWrite>(stream: T) -> Framed<T, LengthDelimitedCodec> {
    LengthDelimitedCodec::builder()
        .max_frame_length(32 * 1024 * 1024)
        .new_framed(stream)
}

pub async fn write_worker_frames<T: Serialize>(
    mut writer: impl Sink<bytes::Bytes, Error = std::io::Error> + Unpin,
    mut frames: mpsc::UnboundedReceiver<T>,
) -> std::io::Result<()> {
    while let Some(frame) = frames.recv().await {
        writer.send(serde_json::to_vec(&frame)?.into()).await?;
    }
    writer.close().await
}

pub async fn accept_worker_stream<T, P, F, Fut>(
    mut request: Request,
    authorized: impl FnOnce(&HeaderMap) -> bool,
    parse: impl FnOnce(Request) -> P,
    command: F,
) -> Response
where
    T: Send + 'static,
    P: Future<Output = Result<T, Response>>,
    F: FnOnce(T, TokioIo<Upgraded>) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    if !authorized(request.headers()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if request
        .headers()
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        != Some(WORKER_STREAM_PROTOCOL)
        || !request
            .headers()
            .get_all(header::CONNECTION)
            .iter()
            .any(|value| {
                value.to_str().is_ok_and(|value| {
                    value
                        .split(',')
                        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
                })
            })
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let stream = hyper::upgrade::on(&mut request);
    let input = match parse(request).await {
        Ok(input) => input,
        Err(response) => return response,
    };
    tokio::spawn(async move {
        match stream.await {
            Ok(stream) => command(input, TokioIo::new(stream)).await,
            Err(error) => tracing::debug!(%error, "Worker stream handshake failed"),
        }
    });
    (
        StatusCode::SWITCHING_PROTOCOLS,
        [
            (header::CONNECTION, "upgrade"),
            (header::UPGRADE, WORKER_STREAM_PROTOCOL),
        ],
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::post};
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::{TcpListener, TcpStream},
    };

    #[tokio::test]
    async fn worker_stream_requires_authorization_and_protocol() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = Router::new().route(
            "/",
            post(|request| async {
                accept_worker_stream(
                    request,
                    |headers| {
                        crate::worker_token_authorized(headers, "x-a4n-worker-token", b"test")
                    },
                    |_| async { Ok(()) },
                    |(), mut stream| async move {
                        stream.write_u32(2).await.unwrap();
                        stream.write_all(b"{}").await.unwrap();
                    },
                )
                .await
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        for (token, protocol, status) in [
            ("invalid", WORKER_STREAM_PROTOCOL, 401),
            ("test", "unknown", 400),
            ("test", WORKER_STREAM_PROTOCOL, 101),
        ] {
            let mut stream = TcpStream::connect(address).await.unwrap();
            stream.write_all(format!(
                "POST / HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\nUpgrade: {protocol}\r\nx-a4n-worker-token: {token}\r\nContent-Length: 0\r\n\r\n"
            ).as_bytes()).await.unwrap();
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            assert!(line.starts_with(&format!("HTTP/1.1 {status} ")), "{line}");
            if status == 101 {
                loop {
                    line.clear();
                    assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                assert_eq!(stream.read_u32().await.unwrap(), 2);
                let mut frame = [0; 2];
                stream.read_exact(&mut frame).await.unwrap();
                assert_eq!(&frame, b"{}");
            }
        }
        server.abort();
    }
}
