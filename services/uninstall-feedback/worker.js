// Nova uninstall feedback relay.
// Receives the uninstaller's JSON payload and opens a GitHub issue using a
// server-side token. Deploy with Wrangler; never embed the GitHub token in the
// Nova client.

const MAX_REASON = 120;
const MAX_DETAILS = 4000;
const MAX_BODY_BYTES = 24_000;

function jsonResponse(status, payload) {
  return new Response(JSON.stringify(payload), {
    status,
    headers: {
      "content-type": "application/json; charset=utf-8",
      "cache-control": "no-store",
    },
  });
}

function cleanText(value, limit) {
  if (typeof value !== "string") return "";
  return value.trim().replace(/\s+/g, " ").slice(0, limit);
}

function cleanDetails(value, limit) {
  if (typeof value !== "string") return "";
  return value.trim().slice(0, limit);
}

function inlineText(value) {
  return value.replace(/`/g, "'");
}

function sanitizeFence(text) {
  return text.replace(/```/g, "``\u200b`");
}

function buildIssueBody(feedback) {
  const submitted = Number.isFinite(feedback.submitted_at_unix)
    ? new Date(feedback.submitted_at_unix * 1000).toISOString()
    : "unknown";
  const lines = [
    "### Uninstall feedback",
    "",
    `- **Reason:** \`${inlineText(feedback.reason)}\``,
    `- **Nova version:** \`${inlineText(feedback.version || "unknown")}\``,
    `- **Installed version:** \`${inlineText(feedback.installed_version || "unknown")}\``,
    `- **Platform:** \`${inlineText(feedback.platform || "unknown")}\``,
    `- **Submitted (UTC):** ${submitted}`,
    "",
    "### Details",
    "",
  ];
  if (feedback.details) {
    lines.push("```text", sanitizeFence(feedback.details), "```");
  } else {
    lines.push("_No additional details were provided._");
  }
  lines.push(
    "",
    "_Submitted automatically by the Nova uninstaller._",
  );
  return lines.join("\n");
}

async function createIssue(env, feedback) {
  const repo = (env.GITHUB_REPO || "GmosNM/Nova---Editor").trim();
  const title = `[Uninstall feedback] ${feedback.reason}`.slice(0, 240);
  const payload = {
    title,
    body: buildIssueBody(feedback),
  };
  const labels = (env.ISSUE_LABELS || "")
    .split(",")
    .map((label) => label.trim())
    .filter(Boolean);
  if (labels.length > 0) {
    payload.labels = labels;
  }
  const response = await fetch(`https://api.github.com/repos/${repo}/issues`, {
    method: "POST",
    headers: {
      accept: "application/vnd.github+json",
      authorization: `Bearer ${env.GITHUB_TOKEN}`,
      "content-type": "application/json",
      "user-agent": "Nova-Uninstall-Feedback-Worker",
      "x-github-api-version": "2022-11-28",
    },
    body: JSON.stringify(payload),
  });
  if (!response.ok) {
    const upstream = (await response.text()).slice(0, 500);
    throw new Error(`GitHub issue creation failed (${response.status}): ${upstream}`);
  }
  const issue = await response.json();
  return {
    issue_url: issue.html_url,
    issue_number: issue.number,
  };
}

export default {
  async fetch(request, env) {
    if (request.method === "OPTIONS") {
      return new Response(null, {
        status: 204,
        headers: {
          "access-control-allow-origin": env.ALLOWED_ORIGIN || "*",
          "access-control-allow-methods": "POST, OPTIONS",
          "access-control-allow-headers": "content-type",
        },
      });
    }
    if (request.method !== "POST") {
      return jsonResponse(405, { error: "method not allowed" });
    }
    const origin = request.headers.get("origin");
    if (origin && env.ALLOWED_ORIGIN && origin !== env.ALLOWED_ORIGIN) {
      return jsonResponse(403, { error: "origin not allowed" });
    }
    const contentType = request.headers.get("content-type") || "";
    if (!contentType.toLowerCase().includes("application/json")) {
      return jsonResponse(415, { error: "content-type must be application/json" });
    }
    const declaredLength = Number(request.headers.get("content-length") || "0");
    if (declaredLength > MAX_BODY_BYTES) {
      return jsonResponse(413, { error: "payload too large" });
    }
    let raw;
    try {
      raw = await request.text();
    } catch {
      return jsonResponse(400, { error: "could not read request body" });
    }
    if (raw.length > MAX_BODY_BYTES) {
      return jsonResponse(413, { error: "payload too large" });
    }
    let parsed;
    try {
      parsed = JSON.parse(raw);
    } catch {
      return jsonResponse(400, { error: "invalid JSON body" });
    }
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return jsonResponse(400, { error: "body must be a JSON object" });
    }
    const reason = cleanText(parsed.reason, MAX_REASON);
    if (!reason) {
      return jsonResponse(400, { error: "reason is required" });
    }
    if (!env.GITHUB_TOKEN) {
      return jsonResponse(500, { error: "feedback service is not configured" });
    }
    const feedback = {
      reason,
      details: cleanDetails(parsed.details, MAX_DETAILS),
      version: cleanText(parsed.version, 64),
      installed_version: cleanText(parsed.installed_version, 64),
      platform: cleanText(parsed.platform, 120),
      submitted_at_unix: Number(parsed.submitted_at_unix) || Math.floor(Date.now() / 1000),
    };
    try {
      const issue = await createIssue(env, feedback);
      return jsonResponse(200, issue);
    } catch (error) {
      console.error(String(error));
      return jsonResponse(502, { error: "could not create GitHub issue" });
    }
  },
};
