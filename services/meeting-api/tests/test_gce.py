from unittest.mock import AsyncMock

import pytest

from meeting_api import meetings


@pytest.mark.asyncio
async def test_cloud_never_overflows_to_runpod(monkeypatch):
    monkeypatch.setenv("ORCHESTRATOR_BACKEND", "gce")
    monkeypatch.setattr(meetings, "LOCAL_BOT_THRESHOLD", 0)
    db = AsyncMock()
    assert await meetings.choose_runtime_backend(db) == (meetings.LOCAL_BACKEND_URL, "gce")
    db.execute.assert_not_awaited()


@pytest.mark.asyncio
@pytest.mark.parametrize("options", [
    {"authenticated": True},
    {"recording_enabled": True},
    {"transcribe_enabled": False},
    {"voice_agent_enabled": True},
    {"video": True},
    {"mode": "browser_session"},
])
async def test_gce_rejects_unsupported_bot_modes(monkeypatch, options):
    monkeypatch.setenv("ORCHESTRATOR_BACKEND", "gce")
    req = meetings.MeetingCreate.model_construct(**options)
    db = AsyncMock()
    with pytest.raises(meetings.HTTPException) as error:
        await meetings.request_bot(req, None, None, ("token", None), db)
    assert error.value.status_code == 422
    db.execute.assert_not_awaited()
