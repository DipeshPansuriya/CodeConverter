import importlib
from contextlib import asynccontextmanager

from fastapi import Depends, FastAPI
from fastapi.middleware.cors import CORSMiddleware

from .api import items
from .api.orders import build_router as orders_router
from .deps import audit_request
from .settings import settings
from . import plugins as extra


@asynccontextmanager
async def lifespan(app: FastAPI):
    warm_cache()
    yield


def warm_cache() -> None:
    pass


def register(application: FastAPI) -> None:
    application.include_router(items.router, prefix=settings.api_prefix)
    application.include_router(orders_router(), prefix="/v1")
    for plugin in extra.load():
        application.include_router(plugin)


def create_app() -> FastAPI:
    app = FastAPI(lifespan=lifespan, dependencies=[Depends(audit_request)])
    app.add_middleware(CORSMiddleware, allow_origins=["*"])
    register(app)
    return app


app = create_app()


@app.middleware("http")
async def time_requests(request, call_next):
    return await call_next(request)


@app.exception_handler(ValueError)
async def on_value_error(request, exc):
    return None


@app.on_event("shutdown")
def close_all():
    pass


@app.get("/health")
def health():
    return {"ok": True}
