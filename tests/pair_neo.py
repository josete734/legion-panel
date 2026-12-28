"""Offline tests. Never call OpenClaw, send a code or connect to a machine."""
import base64
import importlib.util
import json
from pathlib import Path
import unittest
from unittest.mock import patch


SPEC = importlib.util.spec_from_file_location(
    "pair_neo", Path(__file__).resolve().parents[1] / "scripts" / "pair-neo.py"
)
neo = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(neo)
HOST = "mini.sample.ts.net:443"
URL = "wss://mini.sample.ts.net"
DEVICE = "a" * 64
REQUEST = "10000000-0000-4000-8000-000000000000"
SCOPES = ["operator.read", "operator.talk"]
ENTRY = dict(deviceId=DEVICE, platform="windows", deviceFamily="legion",
             displayName="Legion Panel - Neo", role="operator", roles=["operator"],
             clientId="gateway-client", clientMode="ui", scopes=SCOPES, requestId=REQUEST,
             tokens=[dict(role="operator", scopes=SCOPES)])


class Enrollment(unittest.TestCase):
    def test_device_contract(self):
        self.assertTrue(neo.paired({"paired": [ENTRY]}, DEVICE))
        for field, value in (("role", "node"), ("deviceId", "b" * 64), ("owner", True),
                             ("roles", ["operator", "node"]), ("isRepair", True),
                             ("scopes", [*SCOPES, "operator.write"]), ("deviceFamily", "other"),
                             ("tokens", [{"role": "node"}]), ("clientMode", "backend"),
                             ("tokens", [{"role": "operator", "scopes": ["operator.admin"]}])):
            with self.subTest(field=field):
                entry = {**ENTRY, field: value}
                self.assertFalse(neo.paired({"paired": [entry]}, DEVICE))

    def test_exact_pending_request_only(self):
        with patch.object(neo, "local") as cli, patch.object(neo, "devices") as devices:
            for entry in [dict(ENTRY, requestId="old"), dict(ENTRY, deviceId="b"*64),
                          dict(ENTRY, requestedScopes=[*SCOPES, "operator.approvals"])]:
                devices.return_value = {"pending": [entry], "paired": []}
                with self.assertRaises(neo.Stop):
                    neo.approve(DEVICE, REQUEST)
            cli.assert_not_called()
            devices.return_value = {"pending": [ENTRY], "paired": []}
            neo.approve(DEVICE, REQUEST)
            cli.assert_called_once_with("openclaw", "devices", "approve", REQUEST, "--json")

    def test_serve_has_to_be_private_and_local(self):
        route = {"Handlers": {"/": {"Proxy": "http://127.0.0.1:18789"}}}
        with patch.object(neo, "local") as cli:
            cli.return_value = {"Web": {HOST: route}}
            self.assertEqual(neo.address(), URL)
            for config in [{"Web": {HOST: route}, "AllowFunnel": {HOST: True}},
                           {"Web": {"mini.sample.ts.net:8080": route}},
                           {"Web": {HOST: route, "another.sample.ts.net:443": route}},
                           {"Web": {HOST: {"Handlers": {"/": {"Proxy": "http://example.org"}}}}}]:
                cli.return_value = config
                with self.assertRaises(neo.Stop):
                    neo.address()

    def test_only_a_scoped_short_lived_code_is_forwarded_to_stdin(self):
        dummy = "dummy-token-for-tests-only"
        def qr(access="limited", **extra):
            obj = {"url": URL, "bootstrapToken": dummy, **extra}
            code = base64.urlsafe_b64encode(json.dumps(obj).encode()).decode().rstrip("=")
            return {"gatewayUrl": URL, "setupCode": code, "access": access}
        with patch.object(neo, "address", return_value=URL), patch.object(neo, "local") as cli:
            cli.return_value = qr()
            self.assertEqual(neo.bootstrap(), (URL, dummy))
            cli.assert_called_once_with("openclaw", "qr", "--voice-node", "--json", "--url", URL)
            self.assertNotIn(dummy, neo.command("pair", "a" * 64, None))
            for data in [qr("full"), qr(token=dummy), qr(password=dummy), qr(url="wss://other.sample.ts.net")]:
                cli.return_value = data
                with self.assertRaises(neo.Stop):
                    neo.bootstrap()

    def test_linked_device_is_not_overwritten_or_reenrolled(self):
        with patch.object(neo, "run", return_value="present") as run, \
             patch.object(neo, "devices") as devices, \
             patch("sys.argv", ["pair-neo", "pair", "--binary", __file__]):
            with self.assertRaises(neo.Stop):
                neo.main()
            devices.assert_not_called()
            self.assertEqual(run.call_count, 1)
            self.assertEqual(run.call_args.args[0], "status")


if __name__ == "__main__":
    unittest.main()
