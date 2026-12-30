import { NextRequest, NextResponse } from "next/server";
import { cookies } from "next/headers";
import { getAuthCookieName } from "@/lib/auth-cookies";

/**
 * DELETE /api/profile/keys/:id — revoke an API key via admin API
 */
export async function DELETE(
  _request: NextRequest,
  { params }: { params: Promise<{ id: string }> }
) {
  const KIOKU_ADMIN_API_URL = process.env.KIOKU_ADMIN_API_URL || "";
  const KIOKU_ADMIN_API_KEY = process.env.KIOKU_ADMIN_API_KEY || "";

  if (!KIOKU_ADMIN_API_URL || !KIOKU_ADMIN_API_KEY) {
    return NextResponse.json({ error: "Admin API URL/key not configured" }, { status: 503 });
  }

  const cookieStore = await cookies();
  const token = cookieStore.get(getAuthCookieName())?.value;
  if (!token) {
    return NextResponse.json({ error: "Not authenticated" }, { status: 401 });
  }

  const { id } = await params;

  try {
    const response = await fetch(`${KIOKU_ADMIN_API_URL}/admin/tokens/${id}`, {
      method: "DELETE",
      headers: {
        "X-Admin-API-Key": KIOKU_ADMIN_API_KEY,
        "X-API-Key": token,
      },
    });

    if (!response.ok) {
      return NextResponse.json(
        { error: "Failed to revoke API key" },
        { status: response.status }
      );
    }

    return NextResponse.json({ success: true });
  } catch (error) {
    return NextResponse.json(
      { error: (error as Error).message },
      { status: 500 }
    );
  }
}
