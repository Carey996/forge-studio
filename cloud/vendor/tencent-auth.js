// Adapted for Forge Studio from dsh-novel-forge (Apache-2.0). See NOTICE.
// 腾讯文档官方 Skill 的桌面授权流程（setup.sh 中的 tdoc_check_and_start_auth / tdoc_fetch_token）。
// 只有面板明确请求完成授权时才查询一次。令牌不经过面板，不接收用户传入的兑换地址或 code。
import { randomBytes, randomUUID } from 'node:crypto';
import { TENCENT_AUTH, tencentError } from './tencent.js';

export function createTencentAuth() {
    const attempts = new Map();
    const expired = '授权链接已失效，请重新生成授权链接';
    function start(name) {
        for (const [id, attempt] of attempts) {
            if (attempt.expires <= Date.now() || attempt.name === name) attempts.delete(id);
        }
        if (attempts.size >= 16) throw new Error('等待授权的连接过多，请稍后再试');
        const id = randomUUID();
        const code = randomBytes(8).toString('hex');
        attempts.set(id, { name, code, expires: Date.now() + 10 * 60_000 });
        return { name, id, url: `${TENCENT_AUTH}&authType=1&code=${code}&mcp_source=desktop` };
    }

    async function finish(name, id, cancel) {
        const attempt = attempts.get(id);
        if (!attempt || attempt.name !== name) throw new Error(expired);
        if (cancel || attempt.expires <= Date.now()) {
            attempts.delete(id);
            if (cancel) return;
            throw new Error(expired);
        }
        if (attempt.busy) throw new Error('正在查询本次授权，请稍候');
        attempt.busy = true;
        let result;
        try {
            const response = await fetch(`https://docs.qq.com/oauth/v2/mcp/token/get?code=${attempt.code}`, {
                redirect: 'error', cache: 'no-store', signal: AbortSignal.timeout(10000),
            });
            if (!response.ok) throw new Error();
            result = await response.json();
        } catch {
            throw new Error('未能连接腾讯文档授权服务，请稍后重试或使用手动配置');
        } finally {
            attempt.busy = false;
        }
        if (attempts.get(id) !== attempt || attempt.expires <= Date.now()) throw new Error(expired);
        if (Number(result?.ret) === 11510) throw new Error('腾讯文档尚未确认授权。请在浏览器完成授权后再次点击保存，无需生成新链接。');
        attempts.delete(id);
        const token = result?.data?.token;
        if ((result?.ret != null && Number(result.ret) !== 0) || typeof token !== 'string' || !token || token === 'null') {
            throw new Error(tencentError(result?.ret) || '未取得腾讯文档授权，请重新生成链接或使用手动配置');
        }
        return token;
    }
    return { start, finish };
}
