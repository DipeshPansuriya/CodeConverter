from sqlalchemy import delete, select, text
from sqlalchemy.orm import Session

from . import models
from .models import Item as Product


class ItemRepo:
    def __init__(self, db: Session):
        self.db = db

    def all(self, offset: int):
        return self.db.scalars(select(Product).offset(offset)).all()

    def add(self, name: str):
        item = Product(name=name)
        self.db.add(item)
        self.audit(name)
        return item

    def remove(self, item_id: int):
        self.db.execute(delete(models.Item).where(models.Item.id == item_id))

    def audit(self, what: str):
        self.db.execute(text("INSERT INTO audit_log (what) VALUES (:what)"), {"what": what})

    def search(self, column: str):
        return self.db.execute(text(f"SELECT {column} FROM items"))

    def recent_orders(self):
        return self.db.query(models.Order).all()


def send_receipt(item_id: int) -> None:
    pass
