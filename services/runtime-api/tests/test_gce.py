import json
from unittest.mock import AsyncMock

import fakeredis.aioredis
import httpx
import pytest
from fastapi import HTTPException
from fastapi.testclient import TestClient

from runtime_api import config, state
from runtime_api.backends import ContainerSpec
from runtime_api.backends.gce import GCEBackend
from runtime_api.main import create_app


@pytest.fixture
def backend(monkeypatch):
    for key, value in {
        "GCE_PROJECT": "kioku-test",
        "GCE_ZONE": "asia-southeast2-a",
        "GCE_TEMPLATE": "templates/kioku",
        "GCE_BOT_ACCOUNT": "bot@example.org",
        "GCE_CALLBACK_BASE": "http://10.43.0.10:8091",
        "GCE_AUDIENCE": "kioku",
    }.items():
        monkeypatch.setenv(key, value)
    client = GCEBackend()
    client.redis = fakeredis.aioredis.FakeRedis(decode_responses=True)
    client._api = AsyncMock(return_value={"name": "operation", "targetId": "302"})
    return client


@pytest.fixture
def spec():
    return ContainerSpec(
        name="meeting-12-abc",
        image="ignored",
        labels={"runtime.profile": "meeting"},
        env={
            "BOT_CONFIG": json.dumps(
                {
                    "transcriptionServiceUrl": "http://host:8000",
                    "meetingUrl": "https://example.org/meeting",
                    "connectionId": "session",
                    "internalSecret": "control-plane-secret",
                }
            )
        },
    )


def instance(backend):
    return {
        "id": "302",
        "status": "RUNNING",
        "labels": {"kioku_role": "bot"},
        "serviceAccounts": [{"email": backend.account}],
    }


@pytest.mark.asyncio
async def test_identity_bound_bootstrap(backend, spec):
    vm = await backend.create(spec)
    request = backend._api.call_args.kwargs
    assert request["params"]["sourceInstanceTemplate"] == backend.template
    assert request["json"] == {"name": vm}
    assert "meetingUrl" not in await backend.redis.hget("gce:jobs", spec.name)
    backend._api.return_value = instance(backend)
    identity = {
        "project_id": backend.project,
        "zone": backend.zone,
        "instance_name": vm,
        "instance_id": "301",
    }
    claims = {"email": backend.account, "google": {"compute_engine": identity}}
    with pytest.raises(HTTPException):
        await backend.claim(claims)
    identity["instance_id"] = "302"
    cfg = await backend.claim(claims)
    assert cfg["internalSecret"] != "control-plane-secret"
    assert cfg["meetingApiCallbackUrl"].endswith(f"/{spec.name}/exited")
    with pytest.raises(HTTPException):
        await backend.claim(claims)
    await backend.shutdown()


@pytest.mark.asyncio
async def test_capacity_and_profile(backend, spec):
    backend.limit = 1
    spec.gpu = True
    with pytest.raises(ValueError):
        await backend.create(spec)
    spec.gpu = False
    await backend.create(spec)
    with pytest.raises(ValueError, match="capacity"):
        await backend.create(spec)
    assert backend._api.await_count == 1
    await backend.shutdown()


@pytest.mark.asyncio
async def test_preempted_vm_after_restart(backend, spec):
    await backend.create(spec)
    await state.set_container(
        backend.redis, spec.name, {"status": "running", "container_id": "bot"}
    )
    backend.pending.clear()
    job = json.loads(await backend.redis.hget("gce:jobs", spec.name))
    exit_cb = AsyncMock()
    backend._api.side_effect = [None, {"status": "PENDING"}, None, {"status": "DONE"}]
    await backend._check(spec.name, job, exit_cb)
    exit_cb.assert_not_awaited()
    await backend._check(spec.name, job, exit_cb)
    exit_cb.assert_awaited_once_with(spec.name, 1)
    await backend.shutdown()


@pytest.mark.asyncio
async def test_delete_only_managed_instance(backend, spec):
    vm = await backend.create(spec)
    backend._api.return_value = {**instance(backend), "id": "303"}
    with pytest.raises(ValueError, match="foreign"):
        await backend.remove(spec.name)
    backend._api.return_value = {**instance(backend), "labels": {}}
    with pytest.raises(ValueError, match="foreign"):
        await backend.remove(spec.name)
    backend._api.return_value = instance(backend)
    await backend.remove(spec.name)
    backend._api.assert_awaited_with("DELETE", f"instances/{vm}")
    backend._api.side_effect = [None, {"status": "DONE"}]
    await backend.remove(spec.name)
    assert not await backend.redis.hlen("gce:jobs")
    await backend.shutdown()


@pytest.mark.asyncio
async def test_invalid_request_releases_slot(backend, spec):
    response = httpx.Response(403, request=httpx.Request("POST", "https://example.org"))
    backend._api.side_effect = httpx.HTTPStatusError(
        "denied", request=response.request, response=response
    )
    with pytest.raises(httpx.HTTPStatusError):
        await backend.create(spec)
    assert not backend.pending
    assert not await backend.redis.hlen("gce:jobs")
    await backend.shutdown()


def test_bot_network_cannot_manage_vms(monkeypatch):
    monkeypatch.setattr(config, "ORCHESTRATOR_BACKEND", "gce")
    client = TestClient(create_app())
    assert client.get("/containers", headers={"X-Forwarded-For": "127.0.0.1"}).status_code == 403
    assert client.post("/scheduler/jobs").status_code == 403


@pytest.mark.asyncio
async def test_callback_scoped_to_connection(backend, spec, monkeypatch):
    monkeypatch.setattr(config, "ORCHESTRATOR_BACKEND", "gce")
    monkeypatch.setenv("INTERNAL_API_SECRET", "host-only")
    await backend.create(spec)
    job = json.loads(await backend.redis.hget("gce:jobs", spec.name))
    app = create_app()
    app.state.backend = backend
    backend.http.post = AsyncMock(return_value=httpx.Response(200, json={"ok": True}))
    path = f"/gce/callback/{spec.name}/status_change"
    headers = {"X-Internal-Secret": job["callback_key"]}
    body = {"connection_id": "session", "status": "completed", "bot_logs": ["private"]}
    async with httpx.AsyncClient(
        transport=httpx.ASGITransport(app=app, client=("10.43.0.22", 8000)),
        base_url="http://test",
    ) as client:
        assert (await client.post(path, json=body)).status_code == 403
        other = {**body, "connection_id": "someone-else"}
        assert (await client.post(path, json=other, headers=headers)).status_code == 403
        backend.http.post.assert_not_awaited()
        assert (await client.post(path, json=body, headers=headers)).status_code == 200
    forwarded = backend.http.post.call_args.kwargs
    assert forwarded["headers"] == {"X-Internal-Secret": "host-only"}
    assert forwarded["json"]["container_id"] == spec.name
    assert "bot_logs" not in forwarded["json"]
    assert await backend.redis.get("gce:complete:" + spec.name)
    await backend.shutdown()
