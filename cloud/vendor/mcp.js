// Adapted for Forge Studio from dsh-novel-forge (Apache-2.0). See NOTICE.
// 连接由进程或宿主设置提供。书稿及同步请求只能选择已配置的别名。
import { TENCENT_ENDPOINT, tencentError } from './tencent.js';
import { endpoints } from './oauth.js';
const PROTOCOL = '2025-06-18';
const MAX_BYTES = 4 * 1024 * 1024;

export function documentServers(raw = process.env.NOVEL_FORGE_DOCUMENTS) {
    if (!raw) return new Map();
    let config;
    try { config = JSON.parse(raw); } catch { throw new Error('NOVEL_FORGE_DOCUMENTS 必须是 JSON 对象'); }
    if (!config || typeof config !== 'object' || Array.isArray(config)) throw new Error('文档服务配置应为对象');
    const servers = new Map();
    for (const [name, spec] of Object.entries(config)) {
        if (!/^[a-zA-Z][\w-]{0,39}$/.test(name) || !['google', 'notion', 'tencent', 'mcp'].includes(spec?.provider)) {
            throw new Error('文档服务名称或 provider 无效');
        }
        const { provider, urlEnv, tokenEnv } = spec;
        for (const key of [urlEnv, tokenEnv]) {
            if (key !== undefined && (typeof key !== 'string' || !/^[A-Z_][A-Z_0-9]*$/.test(key))) throw new Error('凭据和地址请使用环境变量名');
        }
        const endpoint = urlEnv ? process.env[urlEnv] : spec.url ?? ({
            tencent: TENCENT_ENDPOINT, google: endpoints.google.resource, notion: endpoints.notion.resource,
        })[provider];
        let url;
        try { url = new URL(endpoint); } catch { throw new Error(`文档服务 ${name} 缺少有效 URL`); }
        const loopback = ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);
        if (url.username || url.password || url.hash || (url.protocol !== 'https:' && !(loopback && url.protocol === 'http:'))) {
            throw new Error('文档服务须使用 HTTPS（本机调试可用 HTTP），禁止 URL 用户信息或片段');
        }
        const tools = spec.tools ?? {};
        if (typeof tools !== 'object' || Array.isArray(tools)) throw new Error('tools 必须是对象');
        for (const [key, tool] of Object.entries(tools)) {
            if (!['read', 'write'].includes(key) || typeof tool !== 'string' || !/^[\w.-]{1,128}$/.test(tool)) throw new Error('文档工具名无效');
        }
        if (tokenEnv && !process.env[tokenEnv]) throw new Error(`文档服务 ${name} 未设置 ${tokenEnv}`);
        servers.set(name, { name, provider, url, tokenEnv, tools });
    }
    return servers;
}

// Streamable HTTP：既支持单条 JSON，也支持通知、空心跳与响应混排的 SSE。
// 拿到匹配 id 即关流。失败不重试写请求，避免超时后重复发布。
async function readMessage(response, id) {
    const sse = response.headers.get('content-type')?.includes('text/event-stream');
    const decoder = new TextDecoder('utf-8', { fatal: true });
    let total = 0;
    let buffer = '';
    for await (const bytes of response.body) {
        total += bytes.length;
        if (total > MAX_BYTES) throw new Error('响应过大');
        buffer += decoder.decode(bytes, { stream: true });
        if (!sse) continue;
        let boundary;
        while ((boundary = /\r?\n\r?\n/.exec(buffer))) {
            const event = buffer.slice(0, boundary.index);
            buffer = buffer.slice(boundary.index + boundary[0].length);
            const data = event.split(/\r?\n/).filter(l => l.startsWith('data:')).map(l => l.slice(5).trimStart()).join('\n');
            if (!data) continue;
            const message = JSON.parse(data);
            if (message.id === id) return message;
        }
    }
    return JSON.parse(buffer + decoder.decode());
}

export async function listDocumentTools(list, definitions) {
    const names = new Set();
    let cursor;
    for (let page = 0; page < 10; page++) {
        const result = await list(cursor);
        if (!Array.isArray(result.tools)) throw new Error('MCP 工具列表无效');
        for (const tool of result.tools) {
            if (typeof tool?.name !== 'string') continue;
            names.add(tool.name);
            definitions?.set(tool.name, tool.inputSchema);
        }
        cursor = result.nextCursor;
        if (!cursor) break;
    }
    return names;
}

export async function withDocumentMcp(server, signal, work) {
    const headers = { 'content-type': 'application/json', accept: 'application/json, text/event-stream' };
    const token = server.accessToken ? await server.accessToken() : server.tokenEnv ? process.env[server.tokenEnv] : server.token;
    if (server.url.href === endpoints[server.provider]?.resource && !token) {
        throw new Error('请在叙炉设置中完成浏览器授权，或配置 MCP 访问令牌');
    }
    const official = server.provider === 'tencent' && server.url.href === TENCENT_ENDPOINT;
    if (official && !token) throw new Error('腾讯文档需要个人 Token，请在叙炉设置中添加');
    if (token) headers.authorization = official ? token : `Bearer ${token}`;
    let seq = 0;
    async function rpc(method, params, notification = false) {
        const id = notification ? undefined : ++seq;
        const timer = AbortSignal.timeout(15000);
        const label = params.name ?? method;
        let res;
        let msg;
        try {
            res = await fetch(server.url, {
                method: 'POST', headers, redirect: 'error', signal: signal ? AbortSignal.any([signal, timer]) : timer,
                body: JSON.stringify({ jsonrpc: '2.0', id, method, params }),
            });
            if (res.ok && !notification) msg = await readMessage(res, id);
            else await res.body?.cancel();
        } catch {
            throw new Error(`MCP ${label} 连接中断、超时或响应无效，请重新预览确认状态`);
        }
        // 仅初始化时兼容要求 Bearer 的接入版本；工具调用（尤其写入）绝不自动重试。
        if (official && res.status === 401 && method === 'initialize' && headers.authorization === token) {
            headers.authorization = `Bearer ${token}`;
            return rpc(method, params);
        }
        if (official && res.status === 401) throw new Error(tencentError(400006));
        if (res.status === 401 && server.oauth) throw new Error('访问令牌失效，请重新授权并再次预览');
        if (!res.ok) throw new Error(`MCP ${label} 请求失败（HTTP ${res.status}），请检查授权并重新预览`);
        if (notification) return;
        if (msg?.id !== id || msg.jsonrpc !== '2.0' || msg.error || !msg.result || msg.result.isError) {
            if (server.provider === 'tencent') {
                const reason = tencentError(msg?.error ?? msg?.result?.content?.[0]?.text);
                if (reason) throw new Error(reason);
            }
            throw new Error(`MCP ${label} 调用失败，请检查工具、权限或版本后重新预览`);
        }
        if (method === 'initialize') {
            const session = res.headers.get('mcp-session-id');
            if (session) headers['mcp-session-id'] = session;
        }
        return msg.result;
    }
    try {
        const init = await rpc('initialize', {
            protocolVersion: PROTOCOL, capabilities: {}, clientInfo: { name: 'forge-studio-documents', version: '1.0.0' },
        });
        if (!['2025-03-26', PROTOCOL, '2025-11-25'].includes(init.protocolVersion) || !init.capabilities?.tools) {
            throw new Error('文档 MCP 不支持所需协议或工具能力');
        }
        headers['mcp-protocol-version'] = init.protocolVersion;
        await rpc('notifications/initialized', {}, true);
        return await work(async (name, args) => {
            const result = await rpc('tools/call', { name, arguments: args });
            if (result.structuredContent) return result.structuredContent;
            const parts = result.content;
            if (!Array.isArray(parts) || parts.length !== 1 || typeof parts[0]?.text !== 'string') {
                throw new Error(`MCP ${name} 未返回单份完整文本`);
            }
            const text = parts[0].text;
            try {
                const json = JSON.parse(text);
                if (json && typeof json === 'object') return json;
            } catch { /* 普通文本 */ }
            return text;
        }, cursor => rpc('tools/list', cursor ? { cursor } : {}));
    } finally {
        if (headers['mcp-session-id']) {
            await fetch(server.url, { method: 'DELETE', headers, redirect: 'error', signal: AbortSignal.timeout(2000) })
                .then(r => r.body?.cancel()).catch(() => {});
        }
    }
}
