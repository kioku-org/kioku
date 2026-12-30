// Keep older self-hosted environments usable for one release during the rename.
export function register() {
  for (const suffix of [
    "API_URL", "PUBLIC_API_URL", "ALLOW_DIRECT_LOGIN", "ADMIN_API_KEY",
    "ADMIN_API_URL", "API_KEY", "AUTH_COOKIE_NAME", "USER_INFO_COOKIE_NAME",
  ]) {
    const previous = process.env[`KIOKU_${suffix}`];
    if (previous !== undefined) process.env[`KIOKU_${suffix}`] ??= previous;
  }
}
