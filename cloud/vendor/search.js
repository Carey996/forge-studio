// Adapted for Forge Studio from dsh-novel-forge (Apache-2.0). See NOTICE.
// 只从项目目录生成候选。直接输入的 ID 和已有关联每次也必须通过同一份目录校验。
import { listDocumentTools, withDocumentMcp } from './mcp.js';
import { tencentResult } from './tencent.js';
import { checkDocumentId, resolveDocumentId, notionTools } from './providers.js';
import { endpoints } from './oauth.js';

const validId = id => typeof id === 'string' && /^[a-zA-Z0-9_-]{1,200}$/.test(id);
const outside = () => new Error('文档不在项目文件夹内，或已移走、不可见。请刷新项目文档列表。');
const titleOf = (title, id) => typeof title === 'string' && title.trim() ? title.trim().slice(0, 160) : id;

export function folderIdFor(provider, input) {
    if (provider === 'notion') {
        const id = resolveDocumentId(provider, input).replaceAll('-', '').toLowerCase();
        if (/^[a-f0-9]{32}$/.test(id)) return id;
        throw new Error('请提供 Notion 项目父页面的链接或 ID');
    }
    if (!['google', 'tencent'].includes(provider)) throw new Error('该服务不支持项目文件夹');
    if (validId(input) && input !== 'root') return input;
    let url;
    try { url = new URL(input); } catch { /* 下方统一报错 */ }
    if (url?.protocol === 'https:' && !url.username && !url.password && !url.port) {
        let id;
        if (provider === 'google' && url.hostname === 'drive.google.com') {
            id = /^\/drive\/(?:u\/\d+\/)?folders\/([\w-]+)\/?$/.exec(url.pathname)?.[1];
        } else if (provider === 'tencent' && url.hostname === 'docs.qq.com') {
            id = /^\/(?:desktop\/mydoc\/|s\/[\w-]+\/)?folder\/([\w-]+)\/?$/.exec(url.pathname)?.[1]
                ?? url.searchParams.get('folderId');
        }
        if (validId(id) && id !== 'root') return id;
    }
    throw new Error('请填写对应平台的项目文件夹链接或 ID，不能使用根目录');
}

// 仅作者在设置里主动选择时列出个人首页文件夹，过滤掉文档与快捷方式。
export async function listTencentFolders(server, signal) {
    if (server?.provider !== 'tencent') throw new Error('请选择腾讯文档服务');
    return withDocumentMcp(server, signal, async call => {
        const folders = [];
        let start = 0;
        for (let page = 0; page < 25; page++) {
            const data = tencentResult(await call('manage.folder_list', { start }));
            if (!Array.isArray(data?.list)) throw new Error('无法读取文件夹列表，请直接粘贴链接');
            for (const item of data.list) {
                if (item?.is_folder && !item.is_link && validId(item.id)) {
                    folders.push({ id: item.id, title: titleOf(item.title, item.id) });
                }
            }
            if (!data.list.length || data.finish !== false) break;
            start += data.list.length;
        }
        return { folders };
    });
}

async function tencentFolder(call, id) {
    const { folder } = tencentResult(await call('manage.query_folder_meta', { folder_id: id }));
    if (folder?.id !== id) throw new Error('无法核实腾讯项目文件夹，请检查 ID 和权限');
    const data = tencentResult(await call('manage.folder_list', { folder_id: id, max_depth: 5, limit: 500 }));
    if (!Array.isArray(data.list) || data.finish === false) throw new Error('腾讯项目目录不完整，请选择更小的文件夹');
    // 接口按层返回。必须有一条完整的父级链，跳过指向别处的快捷方式。
    const parents = new Set([id]);
    const rows = [];
    for (const item of data.list) {
        if (!validId(item?.id) || !parents.has(item.parent_id) || item.is_link) continue;
        if (item.is_folder) { parents.add(item.id); continue; }
        if (item.url ? !/^https:\/\/docs\.qq\.com\/(doc|smartcanvas)\//i.test(item.url)
            : !['doc', 'tencentdoc', 'smartcanvas'].includes(item.ext)) continue;
        rows.push({ documentId: item.id, title: titleOf(item.title, item.id) });
    }
    return { title: titleOf(folder.title, id), rows };
}

async function notionFolder(call, tool, id) {
    const result = await call(tool, { id });
    const raw = result?.text ?? result?.markdown;
    if (typeof raw !== 'string' || result.truncated || result.has_more || /<truncated\b/.test(raw)
        || (result.metadata?.type && result.metadata.type !== 'page')
        || (result.url && folderIdFor('notion', result.url) !== id)) {
        throw new Error('无法核实 Notion 父页面，请选择可读取且完整的项目页');
    }
    const body = /<content>\n?([\s\S]*?)<\/content>/.exec(raw)?.[1] ?? result.markdown;
    if (body == null && !raw.includes('<blank-page')) throw new Error('未找到 Notion 项目页内容');
    const rows = [];
    // 只识别官方子页面块，普通链接、mention、代码示例均不是子页面。
    let fenced = false;
    for (const line of (body ?? '').split('\n')) {
        if (/^\s*`{3}/.test(line)) { fenced = !fenced; continue; }
        if (fenced) continue;
        const page = /^\s*<page\s+url="([^"]+)"[^>]*>(.*?)<\/page>\s*$/.exec(line);
        if (!page) continue;
        const documentId = folderIdFor('notion', page[1].replace(/^\{\{(.*)\}\}$/, '$1'));
        if (documentId !== id) rows.push({ documentId, title: titleOf(page[2], documentId) });
    }
    return { title: titleOf(result.title, id), rows };
}

const googleType = 'application/vnd.google-apps.';
async function googleFolder(server, id, documentId, signal) {
    if (server.url.href !== endpoints.google.resource || (server.oauth && !server.oauth.driveSearch)) {
        throw new Error('请在官方 Google 连接中授权 Drive 文件元数据读取权限，并启用 Drive API');
    }
    const token = server.accessToken ? await server.accessToken() : server.tokenEnv ? process.env[server.tokenEnv] : server.token;
    if (!token) throw new Error('未授权 Google Drive 文件元数据');
    const get = async (suffix, params) => {
        const timeout = AbortSignal.timeout(15000);
        const url = 'https://www.googleapis.com/drive/v3/files' + suffix + '?' + new URLSearchParams({ supportsAllDrives: 'true', ...params });
        const res = await fetch(url, { headers: { authorization: 'Bearer ' + token },
            redirect: 'error', signal: signal ? AbortSignal.any([signal, timeout]) : timeout });
        if (!res.ok) throw new Error('无法读取 Google Drive 文件夹，请检查 Drive API 和元数据权限');
        return res.json();
    };
    const fields = 'id,name,mimeType,parents,trashed';
    const folder = await get('/' + id, { fields });
    if (folder.id !== id || folder.trashed || folder.mimeType !== googleType + 'folder') throw new Error('请选择有效的 Google Drive 文件夹');
    const rows = [];
    const add = file => {
        if (validId(file?.id) && file.mimeType === googleType + 'document' && !file.trashed
            && Array.isArray(file.parents) && file.parents.includes(id)) rows.push({ documentId: file.id, title: titleOf(file.name, file.id) });
    };
    if (documentId) add(await get('/' + checkDocumentId(documentId), { fields }));
    else {
        let pageToken = '';
        for (let i = 0; i < 10; i++) {
            const page = await get('', { q: "'" + id + "' in parents and trashed = false and mimeType = '" + googleType + "document'",
                fields: 'nextPageToken,incompleteSearch,files(' + fields + ')', includeItemsFromAllDrives: 'true', pageSize: '100', pageToken });
            if (page.incompleteSearch || !Array.isArray(page.files)) throw new Error('Google Drive 项目目录不完整');
            page.files.forEach(add);
            pageToken = page.nextPageToken;
            if (!pageToken) break;
        }
        if (pageToken) throw new Error('项目文件夹过大，请选择更小的文件夹');
    }
    return { title: titleOf(folder.name, id), rows };
}

export async function projectFolder(server, id, signal, documentId, session) {
    if (!server || !id || folderIdFor(server.provider, id) !== id) throw new Error('请先在设置中绑定项目文件夹');
    let result;
    if (server.provider === 'google') result = await googleFolder(server, id, documentId, signal);
    else {
        const inspect = async (call, list) => {
            if (server.provider === 'tencent') return tencentFolder(call, id);
            const read = session?.read ?? notionTools(server, await listDocumentTools(list)).tools.read;
            if (!read) throw new Error('缺少 Notion 页面读取工具');
            return notionFolder(call, read, id);
        };
        result = session ? await inspect(session.call, session.list) : await withDocumentMcp(server, signal, inspect);
    }
    if (documentId && !result.rows.some(row => row.documentId === documentId)) throw outside();
    return result;
}

export async function searchDocuments(server, keyword, signal, folderId) {
    if (typeof keyword !== 'string' || keyword.length > 120) throw new Error('请输入不超过 120 字的搜索词');
    const term = keyword.trim().toLowerCase();
    const { rows } = await projectFolder(server, folderId, signal);
    const found = rows.filter(item => item.title.toLowerCase().includes(term));
    const matches = found.slice(0, 50);
    return { matches, next: found.length ? '项目内匹配 ' + found.length + ' 份文档，最多显示 50 份。' : '项目文件夹内未找到匹配文档。' };
}
