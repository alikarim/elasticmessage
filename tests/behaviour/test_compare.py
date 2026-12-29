"""A failed driver cannot supply evidence of agreement."""
import json
import subprocess
import unittest
from unittest.mock import patch

import compare


class DriverChecks(unittest.TestCase):
    def test_two_broken_drivers_are_not_agreement(self):
        for status, output in [
            (1, ''), (1, '{"ok":null}\n'), (0, ''),
            (0, '{"ok":null}\n{"ok":null}\n'), (0, '{}\n'),
            (0, '{"ok":true,"error":"invalid"}\n'), (0, '{"error":null}\n'),
        ]:
            with self.subTest(status=status, output=output):
                proc = subprocess.CompletedProcess([], status, output, "driver failure")
                with patch.object(compare.subprocess, "run", return_value=proc):
                    with self.assertRaises(RuntimeError):
                        compare.first_difference('one', 'two', [{'op': 'tick'}])

    def test_boolean_is_not_an_integer(self):
        answers = [[{"ok": {"repeat": value}}] for value in (True, 1)]
        with patch.object(compare, "ask", side_effect=answers):
            self.assertIsNotNone(compare.first_difference('one', 'two', [{}]))

    def test_null_and_unicode_line_separators(self):
        answers = [{"ok": None}, {"ok": "a\u2028b"}, {"error": "invalid"}]
        data = ''.join(json.dumps(r, ensure_ascii=False) + '\n' for r in answers)
        proc = subprocess.CompletedProcess([], 0, data, '')
        with patch.object(compare.subprocess, "run", return_value=proc):
            self.assertEqual(compare.ask('test', [{}, {}, {}]), answers)


if __name__ == '__main__':
    unittest.main()
