// 两端共用的本地 API 封装：统一 GET/POST、统一 {ok,data,error,code} 处理。
export function createApi(fetchImpl = globalThis.fetch) {
  return async function api(path, body, options = {}) {
    const method = body === undefined ? "GET" : options.method || "POST";
    const init = body === undefined
      ? { method }
      : { method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) };
    const response = await fetchImpl(path, init);
    let payload = null;
    try {
      payload = await response.json();
    } catch {
      payload = { ok: false, error: "响应解析失败" };
    }
    if (!response.ok || !payload || !payload.ok) {
      const error = new Error((payload && payload.error) || "HTTP " + response.status);
      error.code = (payload && payload.code) || null;
      error.status = response.status;
      throw error;
    }
    return payload.data;
  };
}
