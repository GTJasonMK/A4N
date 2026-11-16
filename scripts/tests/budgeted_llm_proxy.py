"""A bounded, loopback-only relay for opt-in live model evaluations."""

from __future__ import annotations

import hmac
import json
import math
import secrets
import select
import socket
import threading
import time
from http.client import HTTPException, HTTPResponse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import HTTPHandler, HTTPSHandler, HTTPRedirectHandler, ProxyHandler, Request, build_opener


class PooledResponse(HTTPResponse):
    reuse_allowed = True

    def abort(self):
        self.reuse_allowed = False
        try:
            self.transport_socket.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass

    def close(self):
        release = getattr(self, "release_connection", None)
        self.release_connection = None
        reusable = self.reuse_allowed and self.isclosed() and not self.will_close and self.length in (None, 0)
        super().close()
        if release is not None:
            release(reusable)


class PooledHttpHandler(HTTPHandler, HTTPSHandler):
    """urllib forces Connection: close; return only fully consumed responses to the pool."""

    def __init__(self, connect_timeout_seconds):
        HTTPSHandler.__init__(self)
        self.connect_timeout_seconds = connect_timeout_seconds
        self.lock = threading.Lock()
        self.idle = {}
        self.closed = False

    def do_open(self, http_class, request, **connection_options):
        key = (http_class, request.host)
        with self.lock:
            if self.closed:
                raise URLError("evaluation relay transport is closed")
            connections = self.idle.setdefault(key, [])
            request_timeout = request.timeout if request.timeout is not None else self.connect_timeout_seconds
            connection = connections.pop() if connections else http_class(
                request.host,
                timeout=min(request_timeout, self.connect_timeout_seconds),
                **connection_options,
            )
        connection.response_class = PooledResponse
        try:
            # An idle socket becoming readable signals peer closure or unsolicited data, before this POST is sent.
            if connection.sock is not None and select.select([connection.sock], [], [], 0)[0]:
                connection.close()
            if connection.sock is None:
                connection.timeout = min(request_timeout, self.connect_timeout_seconds)
                connection.connect()
            connection.sock.settimeout(request_timeout)
            headers = {name.title(): value for name, value in {**request.unredirected_hdrs, **request.headers}.items()}
            connection.request(request.get_method(), request.selector, request.data, headers)
            transport_socket = connection.sock
            response = connection.getresponse()
            response.transport_socket = transport_socket
        except (OSError, HTTPException) as error:
            connection.close()
            raise URLError(error) from error
        response.url, response.msg = request.full_url, response.reason
        response.release_connection = lambda reusable: self.release(key, connection, reusable)
        return response

    def release(self, key, connection, reusable):
        with self.lock:
            if reusable and not self.closed:
                self.idle[key].append(connection)
                return
        connection.close()

    def close(self):
        with self.lock:
            self.closed = True
            connections = [connection for rows in self.idle.values() for connection in rows]
            self.idle.clear()
        for connection in connections:
            connection.close()


class SameOriginRedirect(HTTPRedirectHandler):
    def redirect_request(self, request, response, code, message, headers, new_url):
        before, after = urlsplit(request.full_url), urlsplit(new_url)
        if (before.scheme, before.hostname, before.port) != (after.scheme, after.hostname, after.port):
            raise HTTPError(request.full_url, code, "model relay cannot redirect credentials to another origin", headers, response)
        return super().redirect_request(request, response, code, message, headers, new_url)


class BudgetedLlmProxy:
    def __init__(self, upstream, api_key, *, max_calls, max_output_tokens, timeout_seconds,
                 request_timeout_seconds, connect_timeout_seconds=None, call_timeout_seconds=None, allow_local_http=False, admit_call=None):
        target = urlsplit(upstream)
        if target.username or target.password or target.query or target.fragment or not target.hostname:
            raise ValueError("模型地址必须为无凭证、查询参数或片段的 URL")
        if target.port is not None and not 0 < target.port <= 65535:
            raise ValueError("模型地址端口无效")
        if target.scheme != "https" and not (allow_local_http and target.scheme == "http" and target.hostname in {"127.0.0.1", "localhost", "::1"}):
            raise ValueError("真实模型地址必须使用 HTTPS；本地测试需显式允许 loopback HTTP")
        if connect_timeout_seconds is None:
            connect_timeout_seconds = min(request_timeout_seconds, 60.0)
        if call_timeout_seconds is not None and (not math.isfinite(call_timeout_seconds) or call_timeout_seconds <= 0):
            raise ValueError("单次调用总时限必须为有限正数")
        if not api_key or type(max_calls) is not int or max_calls <= 0 or type(max_output_tokens) is not int or max_output_tokens <= 0 or any(not math.isfinite(value) or value <= 0 for value in (timeout_seconds, request_timeout_seconds, connect_timeout_seconds)):
            raise ValueError("凭证和正数调用/token/时间预算必须明确提供")
        self.origin = f"{target.scheme}://{target.netloc}"
        self.prefix = target.path.rstrip("/")
        self.api_key = api_key
        self.token = secrets.token_urlsafe(32)
        self.max_calls = max_calls
        self.max_output_tokens = max_output_tokens
        self.request_timeout_seconds = request_timeout_seconds
        self.connect_timeout_seconds = connect_timeout_seconds
        self.call_timeout_seconds = call_timeout_seconds
        self.deadline = time.monotonic() + timeout_seconds
        self.lock = threading.Lock()
        self.calls = []
        self.active = set()
        self.stopping = threading.Event()
        self.forwarded_calls = 0
        # Production model clients explicitly bypass environment proxies.
        self.transport = PooledHttpHandler(connect_timeout_seconds)
        self.opener = build_opener(ProxyHandler({}), SameOriginRedirect(), self.transport)
        self.opener.addheaders = []
        proxy = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_POST(self):
                supplied = self.headers.get("Authorization", "").removeprefix("Bearer ") or self.headers.get("x-api-key", "") or self.headers.get("x-goog-api-key", "")
                if not hmac.compare_digest(supplied, proxy.token):
                    self.send_error(401, "evaluation relay credential required")
                    return
                path = urlsplit(self.path).path
                if not (path.endswith(("/chat/completions", "/responses", "/messages")) or path.endswith(":streamGenerateContent")):
                    self.send_error(404, "only model generation endpoints are allowed")
                    return
                try:
                    length = int(self.headers.get("Content-Length", "0"))
                    if not 0 < length <= 262144:
                        raise ValueError("model request must be between 1 and 262144 bytes")
                    body = json.loads(self.rfile.read(length))
                    if path.endswith(":streamGenerateContent") and isinstance(body, dict):
                        body.setdefault("generationConfig", {})
                    cap_output_tokens(body, proxy.max_output_tokens, default_field="max_output_tokens" if path.endswith("/responses") else "max_tokens")
                except (ValueError, TypeError, KeyError) as error:
                    self.send_error(400, str(error))
                    return
                row = {"path": path, "status": None, "correction": "model_output_correction" in json.dumps(body), "usage": None, "stream_completed": False}
                started = time.monotonic()
                with proxy.lock:
                    proxy.calls.append(row)
                    remaining = proxy.deadline - time.monotonic()
                    if proxy.forwarded_calls >= proxy.max_calls or remaining <= 0:
                        row.update(status=429, error="evaluation budget exhausted", duration_ms=0)
                        self.send_error(429, "evaluation budget exhausted")
                        return
                    if admit_call is not None and not admit_call():
                        row.update(status=429, error="shared evaluation budget exhausted", duration_ms=0)
                        self.send_error(429, "shared evaluation budget exhausted")
                        return
                    proxy.forwarded_calls += 1
                headers = {"Content-Type": "application/json", "Accept": self.headers.get("Accept", "text/event-stream")}
                if self.headers.get("User-Agent"):
                    headers["User-Agent"] = self.headers["User-Agent"]
                if path.endswith("/messages"):
                    headers.update({"x-api-key": proxy.api_key, "anthropic-version": self.headers.get("anthropic-version", "2023-06-01")})
                elif path.endswith(":streamGenerateContent"):
                    headers["x-goog-api-key"] = proxy.api_key
                else:
                    headers["Authorization"] = "Bearer " + proxy.api_key
                remote = None
                timer = None
                expired = threading.Event()
                try:
                    request = Request(proxy.origin + self.path, json.dumps(body).encode(), headers)
                    open_timeout = min(proxy.request_timeout_seconds, remaining,
                                       proxy.call_timeout_seconds if proxy.call_timeout_seconds is not None else remaining)
                    try:
                        remote = proxy.opener.open(request, timeout=open_timeout)
                    except HTTPError as error:
                        remote = error
                    def expire():
                        expired.set()
                        remote.abort()
                    if proxy.call_timeout_seconds is not None:
                        row["call_timeout_seconds"] = proxy.call_timeout_seconds
                        timer = threading.Timer(max(0, proxy.call_timeout_seconds - (time.monotonic() - started)), expire)
                        timer.daemon = True
                        timer.start()
                    with proxy.lock:
                        proxy.active.add(remote)
                    row["status"] = remote.status
                    self.send_response(remote.status)
                    self.send_header("Content-Type", remote.headers.get("Content-Type", "application/json"))
                    self.end_headers()
                    if remote.status >= 400:
                        error_body = remote.read(262145)
                        if len(error_body) > 262144:
                            raise OSError("upstream error response exceeds evaluation budget")
                        self.wfile.write(error_body.replace(proxy.api_key.encode(), b"[redacted]"))
                        self.wfile.flush()
                        row["stream_completed"] = True
                        return
                    pending = b""
                    while chunk := remote.read1(65536):
                        row["received_bytes"] = row.get("received_bytes", 0) + len(chunk)
                        if time.monotonic() >= proxy.deadline:
                            raise TimeoutError("evaluation time budget exhausted")
                        self.wfile.write(chunk)
                        self.wfile.flush()
                        pending += chunk
                        lines = pending.split(b"\n")
                        pending = lines.pop()[-262144:]
                        for line in lines:
                            if line.startswith(b"data:"):
                                usage = event_usage(line[5:].strip())
                                if usage is not None:
                                    row["usage"] = {**(row["usage"] or {}), **usage}
                    if expired.is_set():
                        raise TimeoutError("evaluation call deadline exceeded")
                    row["stream_completed"] = True
                except (OSError, URLError, HTTPException, AttributeError) as error:
                    # urllib may clear response.fp while another thread cancels its stream.
                    if isinstance(error, AttributeError) and not proxy.stopping.is_set():
                        raise
                    row["error"] = "evaluation_cancelled" if proxy.stopping.is_set() else "call_deadline_exceeded" if expired.is_set() else type(error).__name__
                    if row["status"] is None:
                        row["status"] = 502
                        try:
                            self.send_error(502, "upstream model transport failed")
                        except ConnectionError:
                            # The caller may have reached its own timeout before the relay.
                            pass
                finally:
                    if timer is not None:
                        timer.cancel()
                    row["duration_ms"] = round((time.monotonic() - started) * 1000)
                    if remote is not None:
                        with proxy.lock:
                            proxy.active.discard(remote)
                        remote.close()

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.base_url = f"http://127.0.0.1:{self.server.server_address[1]}" + self.prefix

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.stopping.set()
        self.server.shutdown()
        with self.lock:
            active = list(self.active)
        for remote in active:
            remote.abort()
            remote.close()
        self.transport.close()
        self.server.server_close()
        self.thread.join(timeout=5)


def cap_output_tokens(body, maximum, *, default_field="max_tokens"):
    if not isinstance(body, dict):
        raise ValueError("model request must be an object")
    if "generationConfig" in body:
        if any(key in body for key in ("max_output_tokens", "max_completion_tokens", "max_tokens")):
            raise ValueError("ambiguous output token budget fields")
        config = body["generationConfig"]
        if not isinstance(config, dict):
            raise ValueError("generationConfig must be an object")
        target, field = config, "maxOutputTokens"
    else:
        target = body
        if sum(key in body for key in ("max_output_tokens", "max_completion_tokens", "max_tokens")) > 1:
            raise ValueError("ambiguous output token budget fields")
        field = next((key for key in ("max_output_tokens", "max_completion_tokens", "max_tokens") if key in body), default_field)
    value = target.get(field, maximum)
    if type(value) is not int or value <= 0:
        raise ValueError("output token cap must be a positive integer")
    target[field] = min(value, maximum)


def event_usage(raw):
    try:
        value = json.loads(raw)
    except (ValueError, UnicodeError):
        return None
    if not isinstance(value, dict):
        return None
    usage = value.get("usage") or value.get("usageMetadata")
    for key in ("response", "message"):
        nested = value.get(key)
        if not usage and isinstance(nested, dict):
            usage = nested.get("usage")
    return usage if isinstance(usage, dict) else None
