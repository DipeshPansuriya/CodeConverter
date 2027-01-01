import importlib


def load():
    return [importlib.import_module(name).router for name in ()]
