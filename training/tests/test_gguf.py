import unittest

from notitia_train import gguf


class GgufTest(unittest.TestCase):
    @unittest.skipUnless(gguf.core_pin(), "the core does not build llama.cpp yet (T-105)")
    def test_the_converter_is_the_llama_cpp_the_core_builds(self):
        self.assertEqual(gguf.LLAMA_CPP, gguf.core_pin())
