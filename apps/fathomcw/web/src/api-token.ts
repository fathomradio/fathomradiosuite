// The listener's API token, kept in local storage. Its own module so code
// and tests that need it do not load the WASM decoder through tune.ts.
export function apiToken(): string {
  try {
    return localStorage.getItem("fathom.apiToken") ?? ""
  } catch {
    return ""
  }
}
