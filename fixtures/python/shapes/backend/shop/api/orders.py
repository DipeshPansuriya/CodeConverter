from fastapi import APIRouter

from shop import deps
from shop.repo import ItemRepo


def build_router():
    router = APIRouter(prefix="/orders")

    @router.get("/recent")
    def recent(db: deps.Db, user=deps.Depends(deps.current_user)):
        return ItemRepo(db).recent_orders()

    return router


unused = APIRouter()


@unused.get("/lost")
def lost():
    return None
