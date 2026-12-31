import { NextResponse } from "next/server";

export const runtime = "nodejs";

export async function GET() {
  const model = process.env.OPENROUTER_LLM_MODEL;
  const hasApiKey = !!process.env.OPENROUTER_API_KEY;
  return NextResponse.json({
    enabled: !!model && hasApiKey,
    provider: "openrouter",
    model: model || null,
    hasApiKey,
  });
}
