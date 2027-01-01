import os
from typing import Annotated

from fastapi import Depends, Header, HTTPException, Query
from fastapi.security import OAuth2PasswordBearer
from sqlalchemy import create_engine
from sqlalchemy.orm import Session

from shop.settings import settings

engine = create_engine(settings.database_url)
oauth2 = OAuth2PasswordBearer(tokenUrl="token")


def get_db():
    with Session(engine) as session:
        yield session


Db = Annotated[Session, Depends(get_db)]


def require_key(x_key: str = Header()) -> None:
    if x_key != os.environ["SHOP_API_KEY"]:
        raise HTTPException(status_code=401)


def current_user(db: Db, token: Annotated[str, Depends(oauth2)]):
    return token


def audit_request() -> None:
    pass


class Paging:
    def __init__(self, page: int = Query(1), size: int = Query(20)):
        self.page = page
        self.size = size

    def offset(self) -> int:
        return (self.page - 1) * self.size


class RoleChecker:
    def __init__(self, role: str):
        self.role = role

    def __call__(self, user=Depends(current_user)):
        if user != self.role:
            raise HTTPException(status_code=403)


admin_only = RoleChecker("admin")


def pick_checker(kind):
    if os.getenv("SHOP_MODE") == "strict":
        return require_key
    return audit_request
