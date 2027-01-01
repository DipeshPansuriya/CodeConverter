# Stand-in of this spike, not setuptools: aiosql 6.2 asks only for its own
# version at import. The Python image of the sample's Dockerfile ships
# setuptools; it is not in the sample's lock and was not installed.
from importlib.metadata import distribution


def require(name):
    return [distribution(name)]
