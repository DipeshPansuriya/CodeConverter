import os
from typing import Annotated

from fastapi import APIRouter, BackgroundTasks, Depends

from .. import deps
from ..deps import Db, Paging, admin_only, require_key as key_check
from ..models import ItemIn
from ..repo import ItemRepo, send_receipt

router = APIRouter(
    prefix="/items",
    dependencies=[Depends(key_check)],
)


def repo(db: Db) -> ItemRepo:
    return ItemRepo(db)


Repo = Annotated[ItemRepo, Depends(repo)]


@router.get(
    "",
    response_model=list[ItemIn],
)
def list_items(items: Repo, paging: Annotated[Paging, Depends()]):
    return items.all(paging.offset())


@router.post("", status_code=201, dependencies=[Depends(admin_only)])
async def add_item(body: ItemIn, items: Repo, tasks: BackgroundTasks):
    item = items.add(body.name)
    tasks.add_task(send_receipt, item.id)
    return item


async def remove_item(item_id: int, items: ItemRepo = Depends(repo)):
    items.remove(item_id)


router.add_api_route("/{item_id}", remove_item, methods=["DELETE"])


@router.api_route("/search", methods=["GET", "POST"])
def search(column: str, items: Repo, gate=Depends(deps.pick_checker("x"))):
    return items.search(column)


@router.get(os.environ["SHOP_EXTRA_PATH"])
def extra():
    return None
