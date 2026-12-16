// Adapted for Forge Studio from dsh-novel-forge (Apache-2.0). See NOTICE.
import { dirname, isAbsolute, join } from 'node:path';
import { randomUUID } from 'node:crypto';
import { createDocumentOAuth, attachOAuth } from './oauth.js';
import { createTencentAuth } from './tencent-auth.js';
import { TENCENT_ENDPOINT, tencentCapabilities } from './tencent.js';
import { documentServers, listDocumentTools, withDocumentMcp } from './mcp.js';
import { documentToolNames, notionTools } from './providers.js';

function parseServer({ name, provider, url = '', token = '' }) {
    if (typeof name !== 'string' || typeof url !== 'string' || typeof token !== 'string'
        || url.length > 8192 || token.length > 16384 || /[^!-~]/.test(token)) {
        throw new Error('请检查服务别名、MCP 地址及令牌，令牌无需 Bearer 前缀');
    }
    if (provider === 'tencent' && (!url || url === TENCENT_ENDPOINT) && !token) {
        throw new Error('请先获取腾讯文档个人 Token 并粘贴到输入框');
    }
    const spec = { provider, url: url || undefined };
    const server = documentServers(JSON.stringify({ [name]: spec })).get(name);
    return { ...server, token };
}

async function probe(server) {
    const definitions = new Map();
    const names = await withDocumentMcp(server, AbortSignal.timeout(20000), (_, list) => listDocumentTools(list, definitions));
    const { readName, writeName } = documentToolNames(server.provider === 'notion' ? notionTools(server, names) : server);
    if (server.provider === 'tencent' && names.has(readName)) {
        const caps = tencentCapabilities(names, server.tools);
        return ['读取', caps.folder && '项目文件夹', definitions.get(caps.create)?.properties?.parent_id && '新建副本', caps.edit && '单段更新'].filter(Boolean).join('、');
    }
    const missing = [readName, writeName].filter(name => !names.has(name));
    if (missing.length) throw new Error(`服务已连接，未找到工具 ${missing.join('、')}`);
    return '读取、写入';
}

export function createDocumentSettings({ fs, file, servers }) {
    if (!isAbsolute(file)) throw new Error('需要绝对配置路径');
    const auth = createTencentAuth();
    const oauth = createDocumentOAuth();
    const env = new Set(servers.keys());
    let saved = new Map();
    let warning = '';
    try {
        if (file && fs.existsSync(file)) {
            const info = fs.lstatSync(file);
            // Windows uses inherited user-profile ACLs instead of POSIX mode bits.
            if (!info.isFile() || (process.platform !== "win32" && (info.mode & 0o077))) throw new Error();
            const records = JSON.parse(fs.readFileSync(file, 'utf8'));
            if (!Array.isArray(records)) throw new Error();
            const loaded = records.map(spec => attachOAuth(parseServer(spec), spec.oauth, commitRefresh));
            for (const server of loaded) saved.set(server.name, server);
            for (const server of loaded) if (!env.has(server.name)) servers.set(server.name, server);
        }
    } catch {
        warning = '本机云文档配置读取失败，已暂停保存。请检查 Forge Studio 目录中的 documents.json 后重启。';
    }

    function persist(next) {
        const tmp = file + '.' + randomUUID();
        try {
            fs.mkdirSync(dirname(file), { recursive: true, mode: 0o700 });
            const records = Array.from(next.values(), ({ name, provider, url, token, oauth }) => ({ name, provider, url: url.href, token, oauth }));
            fs.writeFileSync(tmp, JSON.stringify(records), { flag: 'wx', mode: 0o600 });
            fs.renameSync(tmp, file);
        } catch {
            try { fs.unlinkSync(tmp); } catch { /* 临时文件未创建 */ }
            throw new Error('无法写入云文档配置，请检查本机目录权限和可用空间');
        }
    }

    function commitRefresh(server, fresh) {
        if (saved.get(server.name) !== server) throw new Error('连接已移除或更改，请重新预览');
        // 令牌轮换不改变同步目标，保留 Map 内同一服务对象。
        const next = new Map(saved);
        next.set(server.name, { ...server, ...fresh });
        persist(next);
        Object.assign(server, fresh);
    }

    const view = () => ({
        writable: !!file && !warning, warning, pendingTencent: auth.current(),
        services: Array.from(servers.values(), ({ name, provider, oauth }) => ({ name, provider, environment: env.has(name), ...(oauth ? { renewable: !!oauth.refreshToken, ...(oauth.driveSearch ? { driveSearch: true } : {}) } : {}) })),
    });

    async function configure(body) {
        const { operation, name } = body ?? {};
        if (typeof name !== 'string' || !/^[a-zA-Z][\w-]{0,39}$/.test(name)) {
            throw new Error('服务别名请用英文字母开头，最多 40 位，可含数字、横线和下划线');
        }
        if (operation === 'test') {
            const server = body.provider === undefined ? servers.get(name) : parseServer(body);
            if (!server) throw new Error('找不到该服务，请刷新设置');
            const available = await probe(server);
            return { ...view(), message: `${name} 可访问 MCP 工具列表，检测到${available}工具。请预览文档确认账号和权限。` };
        }
        if (!file || warning) throw new Error(warning || '当前宿主未提供配置目录，请使用 NOVEL_FORGE_DOCUMENTS');
        if (env.has(name)) throw new Error('同名服务由环境变量管理，请换一个别名');
        if (operation === 'oauth-start') {
            if (saved.has(name)) throw new Error('该别名已存在，请更换别名或先移除旧服务');
            return { authorization: await oauth.start(body) };
        }
        if (operation === 'oauth-cancel') {
            await oauth.finish(name, body.attemptId, true);
            return view();
        }
        if (operation === 'tencent-cancel') {
            auth.cancel(name, body.attemptId);
            return view();
        }
        if (operation === 'tencent-start') {
            if (saved.has(name)) throw new Error('此别名已保存，请先移除旧服务或更换别名');
            return { authorization: auth.start(name, body.attemptId) };
        }
        // 只把授权写入固定的官方服务。等待网络期间列表可能变化，拿到结果后再检查别名及复制列表。
        const tencentLogin = operation === 'tencent-finish' || operation === 'tencent-poll';
        const exchange = tencentLogin || operation === 'oauth-finish' || operation === 'tencent-token';
        let spec = body;
        if (operation === 'tencent-token') {
            spec = { name, provider: 'tencent', token: body.token };
            await probe(parseServer(spec));
        }
        if (tencentLogin) {
            const token = await auth.finish(name, body.attemptId, operation === 'tencent-poll');
            if (token === null) return { waiting: true };
            spec = { name, provider: 'tencent', token };
        }
        if (operation === 'oauth-finish') spec = await oauth.finish(name, body.attemptId);
        const next = new Map(saved);
        if (operation === 'save' || exchange) {
            if (saved.has(name)) throw new Error('该别名已存在。更换授权请先移除原服务，再添加同名服务。');
            const server = parseServer(spec);
            if (operation === 'oauth-finish') attachOAuth(server, spec.oauth, commitRefresh);
            next.set(name, server);
        } else if (operation === 'remove') {
            if (!next.delete(name)) throw new Error('没有找到要移除的服务');
        } else throw new Error('未知的服务配置操作');

        persist(next);
        if (tencentLogin || operation === 'tencent-token') auth.cancel(name, body.attemptId);
        saved = next;
        if (saved.has(name)) servers.set(name, saved.get(name));
        else servers.delete(name);
        return { ...view(), message: operation !== 'remove' ? `${name} 已保存，可在「云文档」中选择。` : `已移除 ${name}，保留书稿和云文档。` };
    }
    return { view, configure, dispose: oauth.dispose };
}
