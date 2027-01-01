import asyncpg
from fastapi import Depends, FastAPI, HTTPException, Request
from app.parts import Items, get_repository
from app.settings import AppSettings, ItemsOut, NameOut

app = FastAPI()

async def connect_to_db(app: FastAPI, settings: AppSettings) -> None:
    app.state.pool = await asyncpg.create_pool(
        str(settings.database_url),
        min_size=1,
        max_size=10,
    )

@app.get("/items", response_model=ItemsOut)
async def items(repo: Items = Depends(get_repository(Items))) -> ItemsOut:
    found = await repo.all_names()
    return ItemsOut(names=found)

@app.get("/items/{name}", response_model=NameOut)
async def one(name: str, repo: Items = Depends(get_repository(Items))) -> NameOut:
    return await repo.find(name=name)
