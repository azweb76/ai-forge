// The console is a static export that `forge serve` hosts under /console/ on the API's own origin,
// so it needs no CORS and the API's Host and Origin checks cover it. See design/phases/04-console.md.

/** @type {import('next').NextConfig} */
const nextConfig = {
  output: "export",
  basePath: "/console",
  trailingSlash: true,
  reactStrictMode: true,
  poweredByHeader: false,
  productionBrowserSourceMaps: false,
  images: { unoptimized: true },
};

export default nextConfig;
