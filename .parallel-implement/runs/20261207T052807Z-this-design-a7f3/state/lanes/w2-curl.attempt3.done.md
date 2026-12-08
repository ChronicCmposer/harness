---
lane: w2-curl
wave: 2
attempt: 3
status: complete
assumptions: curl 8.14.1 stays a source-only pin (sha256 f4619a1e2474c4bbfedc88a7c2191209c8334b48fa1f4e53fd584cc12e9120dd). The external BUILD compiles the pinned lib/**/*.c into a static cc_library named curl and now depends on @openssl//:openssl and @zlib//:zlib. The committed lib/curl_config.h was regenerated once by upstream configure against static OpenSSL 3.5.1 and zlib 1.3.1 built for the hermetic linux-aarch64/musl target (--with-openssl, --with-zlib), with libidn2/nghttp2/libssh2/libssh/brotli/zstd/gssapi/libpsl/librtmp and the ldap/rtsp/dict/telnet/tftp/pop3/imap/smtp/gopher/mqtt protocols plus the built-in manual disabled. The header sets USE_OPENSSL/HAVE_LIBSSL/HAVE_LIBZ and the HAVE_OPENSSL_* macros, leaves HTTP and HTTPS enabled, and its runtime probes match musl. MODULE.bazel wiring and the in-repo alias remain wave 3 scope.
confidence: high
started: 2026-12-07T07:50:00Z
finished: 2026-12-07T08:03:44Z
timestamp: 2026-12-07T08:03:44Z
---
## Evidence
- inbox: empty (drained at start and before done)
- defect: the prior committed third_party/curl/overlay/lib/curl_config.h was configured --without-ssl --without-zlib, so HTTPS/TLS and the CA-bundle/git-over-HTTPS path were disabled.
- overlay capture: scratch configure with CC = hermetic-clang aarch64-linux-musl wrapper, --with-openssl=<prefix> --with-zlib=<prefix> (static OpenSSL 3.5.1 + zlib 1.3.1), --without-ca-bundle --without-ca-path, and the previous disable set; configure exit 0. Summary: SSL enabled (OpenSSL v3+), zlib enabled, Protocols: file ftp ftps http https ipfs ipns smb smbs ws wss, Features: alt-svc AsynchDNS HSTS HTTPS-proxy IPv6 Largefile libz NTLM SSL threadsafe TLS-SRP UnixSockets.
- committed header macros: USE_OPENSSL 1, HAVE_LIBSSL 1, HAVE_LIBZ 1, HAVE_OPENSSL_CRYPTO_H/ERR_H/PEM_H/RSA_H/SSL_H/X509_H 1, USE_TLS_SRP 1; CURL_DISABLE_HTTP and CURL_DISABLE_HTTPS undef; CURL_OS "aarch64-unknown-linux-musl".
- renderer: external cc_library(name="curl") deps = ["@openssl//:openssl", "@zlib//:zlib"], includes ["include","lib"], copts HAVE_CONFIG_H/BUILDING_LIBCURL/CURL_STATICLIB/_GNU_SOURCE; stale --without-ssl/--without-zlib docstring removed.
- grep: grep -rn genrule third_party/curl -> no matches, exit 1.
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl build --jobs=2 //third_party/curl:all -> exit 0.
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl test --jobs=2 //third_party:verify_curl -> PASSED 1/1, exit 0.
- external scratch (MODULE wired only in /var/lib/opencode/.cache/harness-bazel/w2-curl-ssl-exttest, outside the repo): bazel --output_base=.../w2-curl-ssl-exttest-ob build --jobs=2 @curl//:curl -> exit 0; bazel-bin/external/+curl+curl/libcurl.a is a current ar archive, 180 members.
- TLS/HTTPS assertion: cc_binary //curl_linktest:curl_linktest (deps @curl//:curl, linkopts -static) build exit 0; file = "ELF 64-bit LSB executable, ARM aarch64 ... statically linked"; run exit 0 printed version=8.14.1, protocols=file ftp ftps http https smb smbs ws wss, then "OK: CURL_VERSION_SSL set and https protocol present". Assertion (curl_version_info(CURLVERSION_NOW)->features & CURL_VERSION_SSL) != 0 AND protocols contains "https" held.
- disconfirming: @curl is not wired in the delivered workspace (MODULE.bazel is wave 3 scope), so the external TLS link proof is out-of-tree. CA bundle/path are intentionally left undefined (configure --without-ca-bundle --without-ca-path) to avoid baking host paths; runtime CA discovery is unchanged from before. Not exercised: macOS, Windows, non-aarch64, shared libraries.
- produced: third_party/curl/pin.json third_party/curl/curl-module-extension.bzl third_party/curl/BUILD.bazel third_party/curl/overlay/lib/curl_config.h
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/curl:all | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl build --jobs=2 //third_party/curl:all | 0 |
| //third_party:verify_curl | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl test --jobs=2 //third_party:verify_curl | 0 |
| @curl//:curl (scratch MODULE-wired) | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl-ssl-exttest-ob build --jobs=2 @curl//:curl | 0 |
| //curl_linktest:curl_linktest (scratch MODULE-wired) | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl-ssl-exttest-ob build --jobs=2 //curl_linktest:curl_linktest | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
