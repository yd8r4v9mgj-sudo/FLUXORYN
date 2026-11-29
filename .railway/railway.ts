// Railway Infrastructure as Code for FLUXORYN.
// Preview with `railway config plan`, apply with `railway config apply`
// (see docs/DEPLOYMENT.md). Change GITHUB_REPO if you fork the project.
import { defineRailway, github, group, postgres, preserve, project, redis, service } from "railway/iac";

const GITHUB_REPO = "yd8r4v9mgj-sudo/FLUXORYN";

export default defineRailway((ctx) => {
  const prod = ctx.environment === "production";

  const db = postgres("postgres");
  const cache = redis("redis");

  // Stateless Rust backend: HTTP API + WebSockets + simulation runner.
  // Every replica can serve any client and execute/resume any run.
  const api = service("api", {
    source: github(GITHUB_REPO, { rootDirectory: "backend" }),
    healthcheck: "/health/ready",
    replicas: prod ? 2 : 1,
    env: {
      DATABASE_URL: db.env.DATABASE_URL,
      REDIS_URL: cache.env.REDIS_URL,
      // Set once in the dashboard (>= 32 random characters); kept across applies.
      JWT_SECRET: preserve(),
      ADMIN_EMAILS: preserve(),
      FRONTEND_ORIGINS: "https://${{web.RAILWAY_PUBLIC_DOMAIN}}",
      RUN_MIGRATIONS: "true",
      MAX_CONCURRENT_RUNS: "16",
      RUN_RATE_LIMIT_PER_HOUR: "60",
      GUEST_RUN_RATE_LIMIT_PER_HOUR: "20",
      DB_MAX_CONNECTIONS: "10",
      LOG_FORMAT: "json",
      RUST_LOG: "info,fluxoryn=info,tower_http=info,sqlx=warn",
    },
  });

  // Static frontend (nginx). API URL is injected at container start.
  const web = service("web", {
    source: github(GITHUB_REPO, { rootDirectory: "frontend" }),
    healthcheck: "/healthz",
    replicas: prod ? 2 : 1,
    env: {
      API_BASE_URL: "https://${{api.RAILWAY_PUBLIC_DOMAIN}}",
    },
  });

  return project("fluxoryn", {
    resources: [group("Data", [db, cache]), group("App", [api, web])],
  });
});
