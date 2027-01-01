import datetime
from typing import List, Optional
from pydantic import BaseModel, BaseSettings, PostgresDsn

class AppSettings(BaseSettings):
    database_url: PostgresDsn

class ItemsOut(BaseModel):
    names: List[str]

class NameOut(BaseModel):
    name: str
    note: Optional[str] = None
    others: int
    seen: Optional[datetime.datetime] = None
