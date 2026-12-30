from admin_models.models import Base as AdminBase, User, KIOKU_SCHEMA as ADMIN_SCHEMA
from meeting_api.models import Base as MeetingBase, Meeting, KIOKU_SCHEMA as MEETING_SCHEMA


def test_kioku_models_use_explicit_kioku_schema():
    assert ADMIN_SCHEMA == "kioku"
    assert MEETING_SCHEMA == "kioku"
    assert AdminBase.metadata.schema == "kioku"
    assert MeetingBase.metadata.schema == "kioku"
    assert User.__table__.schema == "kioku"
    assert Meeting.__table__.schema == "kioku"
