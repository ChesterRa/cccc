import { afterAll, beforeEach } from "vite-plus/test";

const unmockedRequests: string[] = [];

// Install the default before test files register their own fetch mocks.
globalThis.fetch = async (input, init) => {
  const request = typeof input !== "string" && "url" in input ? input : undefined;
  const method = init?.method ?? request?.method ?? "GET";
  let path = "(invalid URL)";
  try {
    path = new URL(request?.url ?? String(input), "http://localhost").pathname;
  } catch {
    // A malformed URL is still an unmocked request.
  }
  // The desktop shell polls the host reading while it shows. A test that does not look at
  // it gets the answer of a daemon without the operation, which hides the reading and ends
  // the polling; a test that does look at it mocks the request itself.
  if (method === "GET" && path === "/api/v1/host-status") {
    return new Response(
      JSON.stringify({ ok: false, error: { code: "unknown_op", message: "unknown op" } }),
      { status: 400, headers: { "content-type": "application/json" } },
    );
  }
  const description = `${method} ${path}`;
  unmockedRequests.push(description);
  throw new TypeError(`Unmocked fetch: ${description}`);
};

function assertNoUnmockedRequests() {
  const requests = unmockedRequests.splice(0);
  if (requests.length > 0) {
    throw new Error(`Unmocked fetch requests:\n${requests.join("\n")}`);
  }
}

beforeEach(({ onTestFinished }) => {
  onTestFinished(assertNoUnmockedRequests);
});
afterAll(assertNoUnmockedRequests);
