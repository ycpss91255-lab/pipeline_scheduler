#!/usr/bin/env python3
"""Module docstring
spanning lines."""
import sys

MSG = """not a docstring # nor comment"""


class A:
    'class docstring'

    def f(self):
        """method docstring"""
        x = "assigned string"
        print(x, f"{x}")
        return sys.argv


async def g():
    """async docstring"""
    "bare string statement"
    return MSG
