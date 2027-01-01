export function resolveTerminalConnectionUrl(
  standardUrl: string,
  customBuilder?: (query: string) => string,
): string {
  return customBuilder ? customBuilder(standardUrl.split("?", 2)[1] || "") : standardUrl;
}
