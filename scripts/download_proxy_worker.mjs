const GITHUB_LATEST_BASE = "https://github.com/jimuzhe/OneGlass/releases/latest/download/";
const GITHUB_LATEST_PAGE = "https://github.com/jimuzhe/OneGlass/releases/latest";

const ALLOWED_ASSETS = new Map([
  ["OneGlass-macOS-arm64.zip", "application/zip"],
  ["OneGlass-Windows-x64.zip", "application/zip"],
  ["OneGlass.exe", "application/vnd.microsoft.portable-executable"],
  ["SHA256SUMS.txt", "text/plain; charset=utf-8"],
]);

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url);

    if (!url.pathname.startsWith("/downloads/")) {
      return env.ASSETS.fetch(request);
    }

    if (request.method !== "GET" && request.method !== "HEAD") {
      return new Response("Method Not Allowed", {
        status: 405,
        headers: { Allow: "GET, HEAD" },
      });
    }

    const fileName = decodeURIComponent(url.pathname.slice("/downloads/".length));

    if (fileName === "version.json") {
      try {
        // Resolve latest tag via GitHub's 302 Location redirect (avoids api.github.com shared-IP 60/hr rate limits)
        const redirResp = await fetch(GITHUB_LATEST_PAGE, {
          method: "GET",
          redirect: "manual",
          headers: {
            "User-Agent": "OneGlass-Edge-Proxy/2.0",
          },
          cf: {
            cacheEverything: true,
            cacheTtlByStatus: {
              "300-399": 300,
              "200-299": 300,
            },
          },
        });
        ctx.waitUntil(redirResp.body?.cancel() ?? Promise.resolve());

        const loc = redirResp.headers.get("location") || "";
        const tagMatch = loc.match(/\/releases\/tag\/([^/?#]+)/);
        if (!tagMatch) {
          return new Response(JSON.stringify({ ok: false, status: redirResp.status }), {
            status: 502,
            headers: { "Content-Type": "application/json; charset=utf-8" },
          });
        }
        const tag = decodeURIComponent(tagMatch[1]);
        const version = tag.replace(/^v/i, "");

        async function probeAssetSize(assetName) {
          try {
            const r = await fetch(GITHUB_LATEST_BASE + encodeURIComponent(assetName), {
              method: "GET",
              redirect: "follow",
              headers: { "User-Agent": "OneGlass-Edge-Proxy/2.0" },
              cf: {
                cacheEverything: true,
                cacheTtlByStatus: { "200-299": 300 },
              },
            });
            const cl = Number(r.headers.get("content-length") || 0);
            ctx.waitUntil(r.body?.cancel() ?? Promise.resolve());
            return r.ok && cl > 0 ? cl : null;
          } catch (_) {
            return null;
          }
        }

        const [macBytes, winBytes] = await Promise.all([
          probeAssetSize("OneGlass-macOS-arm64.zip"),
          probeAssetSize("OneGlass-Windows-x64.zip"),
        ]);

        const payload = JSON.stringify({
          ok: true,
          tag,
          version,
          macBytes,
          winBytes,
        });
        return new Response(request.method === "HEAD" ? null : payload, {
          status: 200,
          headers: {
            "Content-Type": "application/json; charset=utf-8",
            "Cache-Control": "public, max-age=300",
            "Access-Control-Allow-Origin": "*",
            "X-Content-Type-Options": "nosniff",
          },
        });
      } catch (err) {
        return new Response(JSON.stringify({ ok: false }), {
          status: 502,
          headers: { "Content-Type": "application/json; charset=utf-8" },
        });
      }
    }

    const contentType = ALLOWED_ASSETS.get(fileName);
    if (!contentType) {
      return new Response("Not Found", { status: 404 });
    }

    // Note: GitHub Releases redirects to an S3 pre-signed GET URL (HEAD would fail S3 signature check),
    // so always fetch upstream with GET and cancel the stream immediately for HEAD requests.
    const upstreamUrl = GITHUB_LATEST_BASE + encodeURIComponent(fileName);
    try {
      const upstream = await fetch(upstreamUrl, {
        method: "GET",
        redirect: "follow",
        headers: {
          "User-Agent": "OneGlass-Edge-Proxy/2.0",
        },
        cf: {
          cacheEverything: true,
          cacheTtlByStatus: {
            "200-299": 300,
            "404": 15,
            "500-599": 0,
          },
        },
      });

      console.log(
        JSON.stringify({
          event: "github_release_proxy",
          file: fileName,
          method: request.method,
          status: upstream.status,
          cache: upstream.headers.get("cf-cache-status") || "MISS",
        })
      );

      if (!upstream.ok) {
        return new Response(`Upstream release asset unavailable (${upstream.status})`, {
          status: upstream.status === 404 ? 404 : 502,
        });
      }

      const headers = new Headers();
      headers.set("Content-Type", contentType);
      if (fileName !== "SHA256SUMS.txt") {
        headers.set("Content-Disposition", `attachment; filename="${fileName}"`);
      }
      const len = upstream.headers.get("content-length");
      if (len) {
        headers.set("Content-Length", len);
      }
      const etag = upstream.headers.get("etag");
      if (etag) {
        headers.set("ETag", etag);
      }
      headers.set("Cache-Control", "public, max-age=300");
      headers.set("Access-Control-Allow-Origin", "*");
      headers.set("X-Content-Type-Options", "nosniff");
      headers.set("X-OneGlass-Source", "github-releases-latest");

      if (request.method === "HEAD") {
        ctx.waitUntil(upstream.body?.cancel() ?? Promise.resolve());
        return new Response(null, { status: 200, headers });
      }

      return new Response(upstream.body, {
        status: 200,
        headers,
      });
    } catch (err) {
      console.error(
        JSON.stringify({
          event: "github_release_proxy_error",
          file: fileName,
          error: err instanceof Error ? err.message : String(err),
        })
      );
      return new Response("Failed to fetch release asset from GitHub", { status: 502 });
    }
  },
};
