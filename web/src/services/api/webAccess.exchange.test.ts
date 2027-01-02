import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { apiJson, clearAuthToken, onAuthRequired, setAuthToken } from "./base";
import { exchangeWebLogin } from "./webAccess";

const CODE = `wlg_${"ab".repeat(16)}`;

function reply(status: number, body: unknown) {
  return vi.fn(
    async () =>
      new Response(JSON.stringify(body), {
        status,
        headers: { "content-type": "application/json" },
      }),
  );
}

let stopListening = () => {};
const signedOut = vi.fn();

beforeEach(() => {
  signedOut.mockReset();
  stopListening = onAuthRequired(signedOut);
  setAuthToken("group-token");
});

afterEach(() => {
  stopListening();
  clearAuthToken();
  vi.unstubAllGlobals();
});

it("posts the code from this origin without the page's stored bearer", async () => {
  const fetch = reply(200, { ok: true, result: {} });
  vi.stubGlobal("fetch", fetch);

  await expect(exchangeWebLogin(CODE)).resolves.toBe("signed_in");

  const [path, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
  expect(path).toBe("/api/v1/web_access/exchange");
  expect(init.method).toBe("POST");
  expect(init.credentials).toBe("same-origin");
  expect(init.mode).toBe("same-origin");
  expect(new Headers(init.headers).get("authorization")).toBeNull();
  expect(JSON.parse(String(init.body))).toEqual({ code: CODE });
});

it("reports a used link without signing the open page out", async () => {
  const used = { ok: false, error: { code: "web_login_grant_invalid", message: "used" } };
  // The same answer through the app's usual client does sign the page out.
  vi.stubGlobal("fetch", reply(401, used));
  await apiJson("/api/v1/web_access/exchange", { method: "POST" });
  expect(signedOut).toHaveBeenCalledTimes(1);
  signedOut.mockReset();

  vi.stubGlobal("fetch", reply(401, used));
  await expect(exchangeWebLogin(CODE)).resolves.toBe("expired");
  expect(signedOut).not.toHaveBeenCalled();
});

it("tells an address mismatch apart from a failure worth retrying", async () => {
  vi.stubGlobal(
    "fetch",
    reply(403, { ok: false, error: { code: "csrf_origin_invalid", message: "origin" } }),
  );
  await expect(exchangeWebLogin(CODE)).resolves.toBe("origin_mismatch");

  vi.stubGlobal("fetch", reply(502, { ok: false, error: { code: "bad_gateway", message: "" } }));
  await expect(exchangeWebLogin(CODE)).resolves.toBe("failed");

  // A proxy's page with status 200 did not sign anyone in.
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => new Response("<html>sign in to the proxy</html>", { status: 200 })),
  );
  await expect(exchangeWebLogin(CODE)).resolves.toBe("failed");

  vi.stubGlobal(
    "fetch",
    vi.fn(async () => {
      throw new TypeError("offline");
    }),
  );
  await expect(exchangeWebLogin(CODE)).resolves.toBe("failed");
});

it("gives up on a sign-in that stalls, so Sign In can be chosen again", async () => {
  vi.useFakeTimers();
  // AbortSignal.timeout runs on a separate clock in the test environment.
  const timeout = vi.spyOn(AbortSignal, "timeout").mockImplementation((ms) => {
    const deadline = new AbortController();
    setTimeout(() => deadline.abort(), ms);
    return deadline.signal;
  });
  const stalled = vi.fn(
    (_path: string, init: RequestInit) =>
      new Promise<Response>((_, reject) =>
        init.signal?.addEventListener("abort", () => reject(init.signal?.reason)),
      ),
  );
  vi.stubGlobal("fetch", stalled);
  try {
    let result: string | undefined;
    void exchangeWebLogin(CODE).then((value) => (result = value));
    await vi.advanceTimersByTimeAsync(9_999);
    expect(result).toBeUndefined();
    await vi.advanceTimersByTimeAsync(1);
    expect(result).toBe("failed");
    expect(stalled).toHaveBeenCalledTimes(1);
  } finally {
    timeout.mockRestore();
    vi.useRealTimers();
  }
});
