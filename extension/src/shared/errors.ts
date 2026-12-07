/** 主机错误码加扩展自己的三个；每个都在 `_locales` 里有 `err_<码>` 一条。 */
export const ERR_CODES = [
  "noLibrary",
  "libraryOffline",
  "libraryReadOnly",
  "badTarget",
  "tooLarge",
  "unsupported",
  "empty",
  "writeFailed",
  "diskFull",
  "denied",
  "version",
  "queueFailed",
  "unknownRequest",
  "badRequest",
  "sequence",
  "disconnected",
  "noHost",
  "fetchFailed",
  "revealGone",
  "revealFailed",
] as const;

export function errorMessageKey(code: string): string {
  return (ERR_CODES as readonly string[]).includes(code) ? `err_${code}` : "err_unknown";
}

/** 带错误码的异常；码与 `ERR_CODES` 一致。 */
export class CodedError extends Error {
  constructor(public code: string) {
    super(code);
  }
}
