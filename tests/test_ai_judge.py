import json
import unittest
from unittest.mock import patch

from EnglishPractice import ai_judge

class FakeResponse:
    def __init__(self, content):
        self.content = content
    def raise_for_status(self):
        pass
    def json(self):
        return {"choices": [{"message": {"content": self.content}}]}

class JudgeTests(unittest.TestCase):
    def test_sends_prompts_to_openai_compatible_api(self):
        config = {"model": "test-model", "temperature": 0, "base_url": "https://example.test/v1/", "api_key": "secret"}
        with patch.object(ai_judge, "load_config", return_value=config), \
             patch("pathlib.Path.read_text", side_effect=["system", "{symbol}|{canonical_name}|{answer}"]), \
             patch.object(ai_judge.requests, "post", return_value=FakeResponse(json.dumps({"correct": True, "feedback": "ok"}))) as post:
            result = ai_judge.judge_answer("?", "question mark", "question mark")
        self.assertTrue(result["correct"])
        self.assertEqual(post.call_args.args[0], "https://example.test/v1/chat/completions")
        self.assertEqual(post.call_args.kwargs["json"]["messages"][1]["content"], "?|question mark|question mark")

    def test_rejects_non_boolean_correct_value(self):
        config = {"model": "m", "base_url": "https://x", "api_key": "k"}
        with patch.object(ai_judge, "load_config", return_value=config), \
             patch("pathlib.Path.read_text", side_effect=["s", "{answer}"]), \
             patch.object(ai_judge.requests, "post", return_value=FakeResponse("{\"correct\": \"false\"}")):
            with self.assertRaises(ValueError):
                ai_judge.judge_answer("?", "no", "question mark")

if __name__ == "__main__":
    unittest.main()
