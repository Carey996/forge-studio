// Adapted for Forge Studio from dsh-novel-forge (Apache-2.0). See NOTICE.
// 桌面 OAuth。仅监听随机本机端口，回调只接收授权码；确认保存时才向固定官方端点兑换。
import { createServer } from 'node:http';
import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { once } from 'node:events';

export const endpoints = {
    notion: {
        resource: 'https://mcp.notion.com/mcp', authorize: 'https://mcp.notion.com/authorize',
        token: 'https://mcp.notion.com/token', scope: 'default',
    },
    google: {
        resource: 'https://docsmcp.googleapis.com/mcp/v1', authorize: 'https://accounts.google.com/o/oauth2/v2/auth',
        token: 'https://oauth2.googleapis.com/token', scope: 'https://www.googleapis.com/auth/documents',
    },
};
const driveMetadata = 'https://www.googleapis.com/auth/drive.metadata.readonly';
const nonce = () => randomBytes(32).toString('base64url');
const valid = s => typeof s === 'string' && /^[!-~]{1,16384}$/.test(s);
const expired = '本次授权已失效，请取消后重新生成链接';

async function post(endpoint, body, label) {
    let response, data;
    try {
        response = await fetch(endpoint, {
            method: 'POST', redirect: 'error', cache: 'no-store', signal: AbortSignal.timeout(15000),
            ...(body instanceof URLSearchParams ? { body } : {
                headers: { 'content-type': 'application/json' }, body: JSON.stringify(body),
            }),
        });
        data = await response.json();
    } catch { throw new Error(`${label}失败，请检查 叙炉 的网络连接后重试`); }
    if (!response.ok || data?.error) {
        if (data?.error === 'invalid_grant') throw new Error('授权已过期或被撤销，请重新授权');
        if (data?.error === 'invalid_client') throw new Error('OAuth 客户端无效，请检查桌面客户端 ID 和密钥');
        throw new Error(`${label}失败（HTTP ${response.status}），请检查 OAuth 客户端配置`);
    }
    return data;
}

async function exchange(provider, oauth, params) {
    const service = endpoints[provider];
    const body = new URLSearchParams({ client_id: oauth.clientId, ...params });
    if (oauth.clientSecret) body.set('client_secret', oauth.clientSecret);
    if (provider === 'notion') body.set('resource', service.resource);
    const data = await post(service.token, body, '兑换或刷新授权');
    if (!valid(data?.access_token) || (data.token_type && data.token_type.toLowerCase() !== 'bearer')) {
        throw new Error('服务未返回可用的访问令牌，请重新授权');
    }
    if (provider === 'google' && data.scope && !data.scope.split(' ').includes(service.scope)) {
        throw new Error('未授予 Google 文档读写权限，请重新授权');
    }
    const seconds = Number(data.expires_in);
    return {
        token: data.access_token,
        oauth: {
            ...oauth,
            ...(provider === 'google' && data.scope ? { driveSearch: oauth.driveSearch && data.scope.split(' ').includes(driveMetadata) } : {}),
            refreshToken: valid(data.refresh_token) ? data.refresh_token : oauth.refreshToken,
            expiresAt: Number.isFinite(seconds) && seconds > 0 ? Date.now() + seconds * 1000 : 0,
        },
    };
}

export function attachOAuth(server, oauth, commit) {
    if (!oauth) return server;
    if (!['notion', 'google'].includes(server.provider) || server.url.href !== endpoints[server.provider].resource
        || !valid(oauth.clientId) || (oauth.clientSecret && !valid(oauth.clientSecret))
        || (oauth.refreshToken && !valid(oauth.refreshToken))) throw new Error('无效的 OAuth 配置');
    server.oauth = oauth;
    let pending;
    server.accessToken = async () => {
        const current = server.oauth;
        if (!current.expiresAt || current.expiresAt > Date.now() + 60000) return server.token;
        if (!current.refreshToken) throw new Error('此连接的访问令牌已过期，请移除并重新授权');
        // 同一连接只允许一个刷新请求，防止两个 Agent 同时消费轮换令牌。
        pending ??= exchange(server.provider, current, { grant_type: 'refresh_token', refresh_token: current.refreshToken })
            .then(fresh => { commit(server, fresh); return fresh.token; })
            .finally(() => { pending = null; });
        return pending;
    };
    return server;
}

export function createDocumentOAuth() {
    const attempts = new Map();
    function discard(a) {
        attempts.delete(a.id);
        clearTimeout(a.timer);
        a.listener.close();
    }
    function dispose() {
        for (const a of attempts.values()) discard(a);
    }
    async function start({ name, provider, clientId, clientSecret, driveSearch }) {
        if (!['notion', 'google'].includes(provider)) throw new Error('请选择 Notion 或 Google 文档');
        if (provider === 'google' && (!valid(clientId) || !/^[\w-]+\.apps\.googleusercontent\.com$/.test(clientId) || !valid(clientSecret))) {
            throw new Error('请先选择 Google 桌面应用的客户端 JSON 文件，或填写 Client ID 和 Client Secret');
        }
        for (const a of attempts.values()) if (a.name === name) discard(a);
        if (attempts.size >= 8) throw new Error('等待授权的连接过多，请稍后重试');
        const service = endpoints[provider];
        const a = { name, provider, id: randomUUID(), state: nonce(), verifier: nonce(), expires: Date.now() + 600000 };
        const listener = createServer((req, res) => {
            const respond = (status, message) => {
                res.writeHead(status, { 'cache-control': 'no-store', 'referrer-policy': 'no-referrer',
                    'content-type': 'text/plain; charset=utf-8', 'content-security-policy': "default-src 'none'", connection: 'close' });
                res.end(message);
            };
            if (!req.url?.startsWith('/callback?')) return respond(404, '无效请求');
            const request = new URL(req.url, 'http://127.0.0.1');
            const q = request.searchParams;
            if (req.method !== 'GET' || req.headers.host !== a.host || request.pathname !== '/callback'
                || q.get('state') !== a.state || attempts.get(a.id) !== a || a.code || a.denied || Date.now() >= a.expires) {
                return respond(400, '授权回调无效，请返回叙炉检查本次授权。');
            }
            if (q.has('error')) {
                a.denied = true;
                respond(200, '未获得授权，未保存任何连接。请返回叙炉取消或重试。');
            } else if (valid(q.get('code'))) {
                a.code = q.get('code');
                respond(200, '叙炉已收到授权码。请关闭此页，回到 叙炉 点击「已授权，保存服务」。');
            } else return respond(400, '缺少授权码，请重新授权。');
            listener.close();
        });
        a.listener = listener;
        attempts.set(a.id, a);
        a.timer = setTimeout(() => discard(a), 600000);
        a.timer.unref();
        try {
            listener.listen(0, '127.0.0.1');
            await once(listener, 'listening');
            listener.unref();
            a.host = '127.0.0.1:' + listener.address().port;
            a.redirect = 'http://' + a.host + '/callback';
            if (provider === 'notion') {
                const registered = await post('https://mcp.notion.com/register', {
                    client_name: 'Forge Studio', redirect_uris: [a.redirect],
                    token_endpoint_auth_method: 'none', grant_types: ['authorization_code', 'refresh_token'],
                    response_types: ['code'],
                }, '注册 Notion 客户端');
                if (!valid(registered?.client_id)) throw new Error('Notion 未返回有效客户端 ID');
                a.client = { clientId: registered.client_id };
            } else a.client = { clientId, clientSecret, driveSearch: driveSearch === true };
            if (attempts.get(a.id) !== a) throw new Error(expired);
            const params = new URLSearchParams({
                client_id: a.client.clientId, redirect_uri: a.redirect, response_type: 'code',
                state: a.state, scope: a.client.driveSearch ? service.scope + ' ' + driveMetadata : service.scope, code_challenge_method: 'S256',
                code_challenge: createHash('sha256').update(a.verifier).digest('base64url'),
                ...(provider === 'google' ? { access_type: 'offline', prompt: 'consent' } : { resource: service.resource }),
            });
            return { name, id: a.id, url: service.authorize + '?' + params };
        } catch (error) {
            discard(a);
            if (error.code) throw new Error('无法启动本机授权回调，请检查 叙炉 的本机网络权限');
            throw error;
        }
    }

    async function finish(name, id, cancel) {
        const a = attempts.get(id);
        if (!a || a.name !== name || Date.now() >= a.expires) throw new Error(expired);
        if (cancel) { discard(a); return; }
        if (a.denied) throw new Error('未获授权，请取消后重试');
        if (!a.code) throw new Error('尚未收到回调，请在运行 叙炉 的电脑上用浏览器完成授权，再点击保存');
        discard(a);
        const credentials = await exchange(a.provider, a.client, {
            grant_type: 'authorization_code', code: a.code, redirect_uri: a.redirect, code_verifier: a.verifier,
        });
        return { name, provider: a.provider, ...credentials };
    }
    return { start, finish, dispose };
}
