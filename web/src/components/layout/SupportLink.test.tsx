// @vitest-environment happy-dom
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { SupportLink } from "./SupportLink";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
afterEach(() => document.documentElement.removeAttribute("lang"));
const html = () =>
  renderToStaticMarkup(
    <SupportLink className="row" onOpen={() => {}}>
      {(_, label) => label}
    </SupportLink>,
  );

it.each([
  ["en", "en"],
  ["zh", "zh"],
  ["ja", "ja"],
  ["", "en"],
])("opens the public help page in the page language and adds nothing else (%s)", (now, lang) => {
  document.documentElement.lang = now;
  expect(html()).toContain(`href="https://account.cccc.sh/support?lang=${lang}"`);
  expect(html()).toContain('rel="noreferrer"');
});
