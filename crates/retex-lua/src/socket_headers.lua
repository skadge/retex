-- socket.headers: header names in their canonic capitalization, after
-- luasocket's documentation (`canonic["content-type"]` is
-- "Content-Type"); names not listed are capitalized word by word by
-- socket.http.
local M = { _NAME = "socket.headers", _PACKAGE = "socket." }
M._M = M
M.canonic = {}
for _, name in ipairs({
  "Accept", "Accept-Charset", "Accept-Encoding", "Accept-Language", "Accept-Ranges",
  "Age", "Allow", "Authorization", "Cache-Control", "Connection", "Content-Base",
  "Content-Disposition", "Content-Encoding", "Content-Language", "Content-Length",
  "Content-Location", "Content-MD5", "Content-Range", "Content-Transfer-Encoding",
  "Content-Type", "Cookie", "Date", "ETag", "Expect", "Expires", "From", "Host",
  "If-Match", "If-Modified-Since", "If-None-Match", "If-Range",
  "If-Unmodified-Since", "Last-Modified", "Location", "Max-Forwards",
  "MIME-Version", "Pragma", "Proxy-Authenticate", "Proxy-Authorization", "Range",
  "Referer", "Retry-After", "Server", "Set-Cookie", "TE", "Trailer",
  "Transfer-Encoding", "Upgrade", "User-Agent", "Vary", "Via", "Warning",
  "WWW-Authenticate", "Subject", "To", "Cc", "Bcc", "Reply-To", "Message-ID",
  "In-Reply-To", "References", "Received", "Return-Path", "Sender",
}) do
  M.canonic[string.lower(name)] = name
end
return M
