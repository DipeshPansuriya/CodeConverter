from typing import List, Optional
from asyncpg.connection import Connection
from asyncpg.pool import Pool
from fastapi import Depends, HTTPException, Request
from app.queries import queries
from app.settings import NameOut

def _get_db_pool(request: Request) -> Pool:
    return request.app.state.pool

async def _get_connection_from_pool(pool: Pool = Depends(_get_db_pool)):
    async with pool.acquire() as conn:
        yield conn

def get_repository(repo_type):
    def _get_repo(conn: Connection = Depends(_get_connection_from_pool)):
        return repo_type(conn)

    return _get_repo

class Base:
    def __init__(self, conn: Connection) -> None:
        self._conn = conn

    @property
    def connection(self) -> Connection:
        return self._conn

class Items(Base):
    async def all_names(self) -> List[str]:
        rows = await queries.get_all_names(self.connection)
        return [row[0] for row in rows]

    async def find(self, *, name: str) -> NameOut:
        row = await queries.get_item(self.connection, name=name)
        if not row:
            raise HTTPException(status_code=404, detail="no such item")
        total = await self.connection.fetchval("SELECT count(*) FROM items WHERE name <> $1", name)
        return NameOut(name=row["name"], note=row["note"], others=total, seen=row["seen"])

    async def add(self, *, name: str) -> str:
        await queries.add_item(self.connection, name=name)
        return name
