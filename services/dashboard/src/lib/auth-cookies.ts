export function getAuthCookieName(): string {
  return process.env.KIOKU_AUTH_COOKIE_NAME || "kioku-token";
}

export function getUserInfoCookieName(): string {
  return process.env.KIOKU_USER_INFO_COOKIE_NAME || "kioku-user-info";
}
