"""Exercise the evaluation relay against the existing verified TLS/SSE fixture."""

import importlib.util
import json
import socket
import ssl
import subprocess
import tempfile
import threading
import time
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from unittest.mock import patch
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from budgeted_llm_proxy import BudgetedLlmProxy


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("llm_transport_fixture", ROOT / "scripts/performance/llm-transport.py")
FIXTURE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(FIXTURE)


class RelayTlsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        (ROOT / "data").mkdir(exist_ok=True)
        cls.temporary = tempfile.TemporaryDirectory(prefix="relay-tls-", dir=ROOT / "data")
        cls.directory = Path(cls.temporary.name)
        cls.certificate, cls.key = cls.directory / "certificate.pem", cls.directory / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-sha256", "-nodes",
                        "-days", "1", "-subj", "/CN=localhost", "-addext", "subjectAltName=IP:127.0.0.1",
                        "-keyout", str(cls.key), "-out", str(cls.certificate)],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True, timeout=10)
        cls.key.chmod(0o600)
        cls.roots = Path(ssl.get_default_verify_paths().cafile)
        cls.bundle = cls.directory / "trust-bundle.pem"
        cls.bundle.write_bytes(cls.roots.read_bytes() + b"\n" + cls.certificate.read_bytes())

    @classmethod
    def tearDownClass(cls):
        cls.temporary.cleanup()

    def setUp(self):
        self.environment = patch.dict("os.environ", {"SSL_CERT_FILE": str(self.bundle)})
        self.environment.start()
        self.provider = FIXTURE.Provider(self.certificate, self.key)
        self.thread = threading.Thread(target=self.provider.serve_forever, daemon=True)
        self.thread.start()

    def tearDown(self):
        self.provider.shutdown()
        self.provider.server_close()
        self.thread.join(timeout=3)
        self.environment.stop()

    def proxy(self, *, timeout=3, calls=10, call_timeout=None):
        return BudgetedLlmProxy(f"https://127.0.0.1:{self.provider.server_port}/v1", "synthetic-key",
                                max_calls=calls, max_output_tokens=8, timeout_seconds=20,
                                request_timeout_seconds=timeout, call_timeout_seconds=call_timeout)

    def send(self, proxy, model="fixture"):
        request = Request(proxy.base_url + "/chat/completions", json.dumps({"model": model, "messages": []}).encode(),
                          {"Content-Type": "application/json", "Authorization": "Bearer " + proxy.token})
        with urlopen(request, timeout=5) as response:
            return response.read()

    def test_complete_streams_reuse_one_verified_tls_connection(self):
        with self.proxy() as proxy:
            for _ in range(10):
                self.assertIn(b"[DONE]", self.send(proxy))
            self.assertEqual(self.provider.accepted, 1)
            self.assertEqual(len(self.provider.requests), 10)
            self.assertTrue(all(row["authorization"] == "Bearer synthetic-key" for row in self.provider.requests))
            self.assertTrue(all(row["body"]["max_tokens"] == 8 for row in self.provider.requests))
            self.assertTrue(all(row["stream_completed"] and row["usage"]["total_tokens"] == 5 for row in proxy.calls))
        self.assertEqual(proxy.transport.idle, {})

    def test_concurrent_streams_do_not_share_an_in_flight_connection(self):
        with self.proxy(calls=4) as proxy:
            with ThreadPoolExecutor(max_workers=3) as executor:
                responses = list(executor.map(lambda _: self.send(proxy, "steady"), range(3)))
            self.assertTrue(all(b"[DONE]" in body for body in responses))
            accepted = self.provider.accepted
            self.assertGreaterEqual(accepted, 2)
            self.assertLessEqual(accepted, 3)
            self.assertIn(b"[DONE]", self.send(proxy))
            self.assertEqual(self.provider.accepted, accepted)
            self.assertEqual(len(self.provider.requests), 4)

    def test_peer_closed_idle_connection_is_replaced_before_sending(self):
        original = FIXTURE.Handler.do_POST
        closed = threading.Event()

        def close_after_response(handler):
            original(handler)
            handler.close_connection = True
            handler.connection.shutdown(socket.SHUT_RDWR)
            closed.set()

        with patch.object(FIXTURE.Handler, "do_POST", close_after_response), self.proxy(calls=2) as proxy:
            self.assertIn(b"[DONE]", self.send(proxy))
            self.assertTrue(closed.wait(timeout=1))
            self.assertIn(b"[DONE]", self.send(proxy))
            self.assertEqual(self.provider.accepted, 2)
            self.assertEqual(len(self.provider.requests), 2)
            self.assertEqual(proxy.forwarded_calls, 2)
            self.assertTrue(all(row["status"] == 200 and row["stream_completed"] for row in proxy.calls))

    def test_read_timeout_is_not_a_total_stream_timeout_and_never_replays(self):
        with self.proxy(timeout=1, calls=3) as proxy:
            started = time.monotonic()
            self.assertIn(b"[DONE]", self.send(proxy, "steady"))
            self.assertGreater(time.monotonic() - started, 1)
            self.assertNotIn(b"[DONE]", self.send(proxy, "paused"))
            self.assertFalse(proxy.calls[1]["stream_completed"])
            self.assertEqual(proxy.calls[1]["error"], "TimeoutError")
            self.assertIn(b"[DONE]", self.send(proxy))
            self.assertEqual(len(self.provider.requests), 3)
            self.assertEqual(self.provider.accepted, 2)

    def test_untrusted_tls_certificate_is_still_rejected_without_retry(self):
        with patch.dict("os.environ", {"SSL_CERT_FILE": str(self.roots)}), self.proxy() as proxy:
            with self.assertRaises(HTTPError) as caught:
                self.send(proxy)
            self.assertEqual(caught.exception.code, 502)
            caught.exception.close()
            self.assertEqual(self.provider.requests, [])
            self.assertEqual(proxy.forwarded_calls, 1)
            self.assertEqual(proxy.calls[0]["error"], "URLError")

    def test_explicit_call_deadline_interrupts_continuous_output_without_replay(self):
        with self.proxy(timeout=3, calls=2, call_timeout=1) as proxy:
            started = time.monotonic()
            self.assertNotIn(b"[DONE]", self.send(proxy, "steady"))
            self.assertLess(time.monotonic() - started, 2)
            self.assertEqual(proxy.calls[0]["error"], "call_deadline_exceeded")
            self.assertFalse(proxy.calls[0]["stream_completed"])
            self.assertEqual(proxy.calls[0]["call_timeout_seconds"], 1)
            self.assertIn(b"[DONE]", self.send(proxy))
            self.assertEqual(len(self.provider.requests), 2)
            self.assertEqual(self.provider.accepted, 2)

    def test_shutdown_cancels_a_pending_read(self):
        proxy = self.proxy(timeout=5, calls=1)
        proxy.__enter__()
        try:
            with ThreadPoolExecutor(max_workers=1) as executor:
                pending = executor.submit(self.send, proxy, "paused")
                deadline = time.monotonic() + 3
                while not self.provider.requests and time.monotonic() < deadline:
                    time.sleep(.01)
                self.assertTrue(self.provider.requests)
                started = time.monotonic()
                proxy.__exit__(None, None, None)
                self.assertLess(time.monotonic() - started, 1)
                self.assertNotIn(b"[DONE]", pending.result(timeout=2))
        finally:
            if not proxy.stopping.is_set():
                proxy.__exit__(None, None, None)


if __name__ == "__main__":
    unittest.main()
