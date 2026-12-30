"""One template-backed Spot VM per meeting. No guest code or secrets in insert requests."""

import asyncio
import json
import logging
import os
import re
import secrets
import time
import uuid
from contextlib import suppress

import httpx
from fastapi import HTTPException, Request
from fastapi.responses import JSONResponse

from runtime_api import state
from runtime_api.backends import Backend, ContainerInfo, ContainerSpec

log = logging.getLogger(__name__)
BOOT_TTL = 600


def verify_identity(token, audience):
    from google.auth.transport.requests import Request as GoogleRequest
    from google.oauth2.id_token import verify_oauth2_token

    return verify_oauth2_token(token, GoogleRequest(), audience=audience)


async def bootstrap(request: Request):
    """Only the scheduled VM can collect its own config, once, from the private network."""
    backend = request.app.state.backend
    scheme, _, token = request.headers.get("authorization", "").partition(" ")
    if scheme != "Bearer" or not token:
        raise HTTPException(401)
    try:
        claims = await asyncio.to_thread(verify_identity, token, backend.audience)
    except (ValueError, TypeError):
        raise HTTPException(401) from None
    config = await backend.claim(claims)
    return JSONResponse(config, headers={"Cache-Control": "no-store"})


async def callback(name: str, request: Request):
    """Scope the guest credential to status updates for a single connection."""
    backend = request.app.state.backend
    raw = await backend.redis.hget("gce:jobs", name)
    if not raw:
        raise HTTPException(404)
    job = json.loads(raw)
    if not secrets.compare_digest(
        job["callback_key"], request.headers.get("x-internal-secret", "")
    ):
        raise HTTPException(403)
    payload = await request.json()
    if payload.get("connection_id") != job["connection_id"]:
        raise HTTPException(403)
    payload["container_id"] = name
    payload.pop("bot_logs", None)
    response = await backend.http.post(
        "http://127.0.0.1:8080/bots/internal/callback/status_change",
        headers={"X-Internal-Secret": os.environ["INTERNAL_API_SECRET"]},
        json=payload,
    )
    if response.is_success and payload.get("status") == "completed":
        await backend.redis.set("gce:complete:" + name, "1", ex=600)
    return JSONResponse(response.json(), status_code=response.status_code)


class GCEBackend(Backend):
    def __init__(self):
        self.project = os.environ["GCE_PROJECT"]
        self.zone = os.environ["GCE_ZONE"]
        self.template = os.environ["GCE_TEMPLATE"]
        self.account = os.environ["GCE_BOT_ACCOUNT"]
        self.audience = os.environ["GCE_AUDIENCE"]
        self.limit = int(os.getenv("GCE_MAX_BOTS", "3"))
        self.http = httpx.AsyncClient(
            base_url=f"https://compute.googleapis.com/compute/v1/projects/{self.project}/zones/{self.zone}/",
            timeout=8,
            trust_env=False,
        )
        self.pending = {}
        self.lock = asyncio.Lock()
        self.task = None

    async def _api(self, method, path, **kwargs):
        token = await self.http.get(
            "http://metadata.google.internal/computeMetadata/v1/instance/service-accounts/default/token",
            headers={"Metadata-Flavor": "Google"},
            timeout=3,
        )
        token.raise_for_status()
        response = await self.http.request(
            method,
            path,
            headers={"Authorization": "Bearer " + token.json()["access_token"]},
            **kwargs,
        )
        if response.status_code == 404 and method in ("GET", "DELETE"):
            return None
        response.raise_for_status()
        return response.json()

    async def create(self, spec: ContainerSpec):
        if spec.labels.get("runtime.profile") != "meeting" or spec.gpu or spec.mounts:
            raise ValueError("GCE supports only the CPU meeting profile")
        cfg = json.loads(spec.env["BOT_CONFIG"])
        if (
            not cfg.get("transcriptionServiceUrl")
            or cfg.get("authenticated")
            or cfg.get("recordingEnabled")
        ):
            raise ValueError("GCE requires shared transcription and a non-recording guest meeting")
        async with self.lock:
            if await self.redis.hlen("gce:jobs") >= self.limit:
                raise ValueError("GCE bot capacity reached")
            vm = "kioku-bot-" + uuid.uuid4().hex[:24]
            if await self.redis.hexists("gce:jobs", spec.name):
                raise ValueError("Duplicate bot job")
            job = {
                "vm": vm,
                "started": time.time(),
                "connection_id": cfg["connectionId"],
                "callback_key": secrets.token_urlsafe(32),
            }
            cfg.update(
                container_name=spec.name,
                internalSecret=job["callback_key"],
                meetingApiCallbackUrl=f"{os.environ['GCE_CALLBACK_BASE']}/gce/callback/{spec.name}/exited",
            )
            cfg.pop("recordingUploadUrl", None)
            await self.redis.hset("gce:jobs", spec.name, json.dumps(job))
            # Only keep the launch payload in memory. It cannot be replayed after a restart.
            self.pending[vm] = (time.monotonic() + BOOT_TTL, cfg)
            try:
                op = await self._api(
                    "POST",
                    "instances",
                    params={
                        "sourceInstanceTemplate": self.template,
                        "requestId": str(uuid.uuid4()),
                    },
                    json={"name": vm},
                )
                job.update(operation=op["name"], id=str(op.get("targetId", "")))
                await self.redis.hset("gce:jobs", spec.name, json.dumps(job))
            except httpx.HTTPStatusError as exc:
                self.pending.pop(vm, None)
                if 400 <= exc.response.status_code < 500:
                    await self.redis.hdel("gce:jobs", spec.name)
                raise
            except Exception:
                self.pending.pop(vm, None)
                # An insert timeout is ambiguous. Leave the reservation for the reaper.
                raise
        return vm

    async def claim(self, claims):
        gce = claims.get("google", {}).get("compute_engine", {})
        vm = gce.get("instance_name")
        if (
            claims.get("email") != self.account
            or gce.get("project_id") != self.project
            or gce.get("zone") != self.zone
            or vm not in self.pending
        ):
            raise HTTPException(403)
        instance = await self._instance(vm)
        if not instance or str(instance["id"]) != gce.get("instance_id"):
            raise HTTPException(403)
        entry = self.pending.pop(vm, None)
        if not entry or entry[0] <= time.monotonic():
            raise HTTPException(410)
        return entry[1]

    async def _instance(self, vm, expected_id=None):
        if not re.fullmatch(r"kioku-bot-[0-9a-f]{24}", vm):
            raise ValueError("Invalid bot instance name")
        instance = await self._api("GET", f"instances/{vm}")
        if instance and (
            (expected_id and str(instance["id"]) != expected_id)
            or instance.get("labels", {}).get("kioku_role") != "bot"
            or self.account not in [s["email"] for s in instance.get("serviceAccounts", [])]
        ):
            raise ValueError("Refusing to manage a foreign instance")
        return instance

    async def stop(self, name, timeout=10):
        return await self.remove(name)

    async def remove(self, name):
        raw = await self.redis.hget("gce:jobs", name)
        if not raw:
            return True
        job = json.loads(raw)
        vm = job["vm"]
        self.pending.pop(vm, None)
        instance = await self._instance(vm, job.get("id"))
        if instance:
            if instance["status"] != "DELETING":
                await self._api("DELETE", f"instances/{vm}")
        elif not await self._inserting(job):
            await self.redis.hdel("gce:jobs", name)
        return True

    async def _inserting(self, job):
        if time.time() - job["started"] >= BOOT_TTL:
            return False
        if not job.get("operation"):
            return True
        op = await self._api("GET", "operations/" + job["operation"])
        return bool(op and op["status"] != "DONE")

    async def inspect(self, name):
        raw = await self.redis.hget("gce:jobs", name)
        if raw:
            return ContainerInfo(id=json.loads(raw)["vm"], name=name, status="running")

    async def list(self, labels=None):
        rows = await state.list_containers(self.redis, profile="meeting")
        return [
            ContainerInfo(id=row["container_id"], name=row["name"], status=row["status"])
            for row in rows
            if row["status"] == "running"
        ]

    async def exec(self, name, cmd):
        raise NotImplementedError("Remote exec is disabled for GCE")

    async def _check(self, name, job, on_exit):
        vm = job["vm"]
        info = await self._instance(vm, job.get("id"))
        if not info and await self._inserting(job):
            return
        row = await state.get_container(self.redis, name)
        if not row or row.get("status") in ("failed", "stopped") or row.get("delete_requested"):
            await self.remove(name)
            return
        if (
            info
            and info["status"] not in ("TERMINATED", "STOPPED", "DELETING")
            and (vm not in self.pending or self.pending[vm][0] > time.monotonic())
        ):
            return
        completed = await self.redis.get("gce:complete:" + name)
        await on_exit(name, 0 if completed else 1)

    async def listen_events(self, on_exit):
        async def poll():
            while True:
                await asyncio.sleep(15)
                try:
                    jobs = await self.redis.hgetall("gce:jobs")
                    for name, raw in jobs.items():
                        try:
                            await self._check(name, json.loads(raw), on_exit)
                        except Exception:
                            log.exception("GCE lifecycle check failed for %s", name)
                except Exception:
                    log.exception("GCE job scan failed")

        self.task = asyncio.create_task(poll())

    async def shutdown(self):
        if self.task:
            self.task.cancel()
            with suppress(asyncio.CancelledError):
                await self.task
        await self.http.aclose()
