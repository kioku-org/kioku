"""FastAPI application — container lifecycle API.

Startup: connects Redis, initializes the configured backend, reconciles state,
starts the idle management loop and event listener.

Shutdown: cancels background tasks, closes connections.
"""

from __future__ import annotations

import asyncio
import logging
import os
import re

import redis.asyncio as aioredis
from fastapi import FastAPI, Request
from fastapi.middleware.cors import CORSMiddleware
from fastapi.security import APIKeyHeader
from starlette.middleware.base import BaseHTTPMiddleware
from starlette.responses import JSONResponse

from runtime_api import config
from runtime_api.api import router
from runtime_api.lifecycle import handle_container_exit, idle_loop, reconcile_state
from runtime_api.profiles import install_sighup_handler, load_profiles
from runtime_api.scheduler import start_executor, stop_executor
from runtime_api.scheduler_api import scheduler_router

logging.basicConfig(
    level=config.LOG_LEVEL,
    format="%(asctime)s %(levelname)s %(name)s: %(message)s",
)
logger = logging.getLogger("runtime_api")


def create_app() -> FastAPI:
    kioku_env = os.getenv("KIOKU_ENV", "development")
    public_docs = kioku_env != "production"
    app = FastAPI(
        title="Container Lifecycle API",
        description="Generic container orchestration with pluggable backends",
        version="0.1.0",
        docs_url="/docs" if public_docs else None,
        redoc_url="/redoc" if public_docs else None,
        openapi_url="/openapi.json" if public_docs else None,
    )

    # CORS
    cors_origins = os.getenv("CORS_ORIGINS", "*").split(",")
    app.add_middleware(
        CORSMiddleware,
        allow_origins=[o.strip() for o in cors_origins],
        allow_methods=["*"],
        allow_headers=["*"],
    )

    # API key auth middleware (optional — disabled when API_KEYS is empty)
    if config.API_KEYS:
        app.add_middleware(APIKeyMiddleware)

    if config.ORCHESTRATOR_BACKEND == "gce":
        from runtime_api.backends.gce import bootstrap, callback

        app.add_api_route("/gce/bootstrap", bootstrap, methods=["POST"])

        app.add_api_route("/gce/callback/{name}/status_change", callback, methods=["POST"])

        @app.middleware("http")
        async def private_control(request, call_next):
            # Run with --no-proxy-headers. The Meeting API shares this host's loopback.
            guest = re.fullmatch(r"/gce/(bootstrap|callback/[a-zA-Z0-9_-]+/status_change)", request.scope["path"])
            if not guest and (
                not request.client or request.client.host != "127.0.0.1"
            ):
                return JSONResponse(status_code=403, content={"detail": "Local control only"})
            return await call_next(request)

    app.include_router(router)
    app.include_router(scheduler_router)

    @app.on_event("startup")
    async def startup():
        # Redis — v0.10.5 Pack C.1 hardened client config (#267).
        app.state.redis = aioredis.from_url(
            config.REDIS_URL,
            decode_responses=True,
            socket_timeout=10,
            socket_connect_timeout=5,
            socket_keepalive=True,
            health_check_interval=30,
            retry_on_timeout=True,
        )
        await app.state.redis.ping()
        logger.info("Redis connected")

        # Load profiles
        load_profiles()
        install_sighup_handler()

        # Initialize backend
        backend = _create_backend()
        app.state.backend = backend
        await backend.startup()
        logger.info(f"Backend '{config.ORCHESTRATOR_BACKEND}' initialized")

        # Process backend needs Redis reference
        if config.ORCHESTRATOR_BACKEND in ("process", "runpod"):
            backend.set_redis(app.state.redis)

        # Reconcile state with backend reality
        if config.ORCHESTRATOR_BACKEND == "gce":
            # Preserve callback metadata on restart. The VM poller reconciles durable jobs.
            backend.redis = app.state.redis
        else:
            await reconcile_state(app.state.redis, backend)

        # Start event listener for exit detection
        async def on_exit(name: str, exit_code: int):
            await handle_container_exit(app.state.redis, name, exit_code)
            try:
                await backend.remove(name)
            except Exception:
                logger.warning(f"Failed to remove exited container {name}", exc_info=True)

        await backend.listen_events(on_exit)

        # Start idle management loop
        app.state.idle_task = asyncio.create_task(idle_loop(app.state.redis, backend))

        # Start scheduler executor
        app.state.scheduler_task = asyncio.create_task(start_executor(app.state.redis))
        logger.info("Runtime API ready")

    @app.on_event("shutdown")
    async def shutdown():
        if hasattr(app.state, "idle_task"):
            app.state.idle_task.cancel()
        if hasattr(app.state, "scheduler_task"):
            await stop_executor()
            app.state.scheduler_task.cancel()
        if hasattr(app.state, "backend"):
            await app.state.backend.shutdown()
        if hasattr(app.state, "redis"):
            await app.state.redis.close()

    return app


def _create_backend():
    """Create the configured backend instance."""
    backend_name = config.ORCHESTRATOR_BACKEND.lower()

    if backend_name == "gce":
        from runtime_api.backends.gce import GCEBackend
        return GCEBackend()
    if backend_name == "docker":
        from runtime_api.backends.docker import DockerBackend
        return DockerBackend()
    elif backend_name == "kubernetes":
        from runtime_api.backends.kubernetes import KubernetesBackend
        return KubernetesBackend()
    elif backend_name == "process":
        from runtime_api.backends.process import ProcessBackend
        return ProcessBackend()
    elif backend_name == "runpod":
        from runtime_api.backends.runpod import RunPodBackend
        return RunPodBackend()
    else:
        raise ValueError(f"Unknown backend: {backend_name}. Use: docker, kubernetes, process, runpod, gce")


class APIKeyMiddleware(BaseHTTPMiddleware):
    """Simple API key validation from X-API-Key header."""

    async def dispatch(self, request: Request, call_next):
        # Skip auth for health endpoint
        if request.url.path in ("/health", "/docs", "/openapi.json"):
            return await call_next(request)

        # Skip auth if no API keys configured (dev mode)
        if not config.API_KEYS:
            return await call_next(request)

        api_key = request.headers.get("X-API-Key", "")
        if api_key not in config.API_KEYS:
            return JSONResponse(status_code=403, content={"detail": "Missing API token (X-API-Key header)"})

        return await call_next(request)


app = create_app()

if __name__ == "__main__":
    import uvicorn
    uvicorn.run(app, host=config.HOST, port=config.PORT)
