import os

from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    model_config = SettingsConfigDict(env_prefix="SHOP_")

    database_url: str
    api_prefix: str = "/api"


settings = Settings()
REGION = os.environ.get("SHOP_REGION", "eu")
