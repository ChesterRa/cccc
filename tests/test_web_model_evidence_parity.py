import json
import re
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]


def read(relative: str) -> str:
    return (REPO_ROOT / relative).read_text(encoding="utf-8")


def quoted_codes(text: str) -> list[str]:
    return sorted(re.findall(r'"([^"]+)"', text))


class TestWebModelEvidenceParity(unittest.TestCase):
    """Group visitors and exhibits get only a recognized evidence code; the Web explains each."""

    def test_web_explains_every_code_the_core_recognizes(self) -> None:
        core = re.search(
            r"fn browser_submission_code\(.*?matches!\(\s*code,(.*?)\)",
            read("crates/cccc-core/src/ledger/browser_delivery.rs"),
            re.S,
        )
        web = re.search(
            r"WEB_MODEL_DELIVERY_EVIDENCE_CODES[^=]*= new Set\(\[(.*?)\]\)",
            read("web/src/utils/webModelDeliveryStatus.ts"),
            re.S,
        )
        self.assertIsNotNone(core)
        self.assertIsNotNone(web)
        codes = quoted_codes(core.group(1))
        self.assertGreater(len(codes), 0)
        self.assertEqual(quoted_codes(web.group(1)), codes)
        for lang in ("en", "zh", "ja"):
            chat = json.loads(read(f"web/src/i18n/locales/{lang}/chat.json"))
            self.assertEqual(sorted(chat["webModelDelivery"]["evidence"]), codes, lang)


if __name__ == "__main__":
    unittest.main()
