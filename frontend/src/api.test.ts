import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { api, ApiError, downloadApiFile } from './api'

describe('api client', () => {
  beforeEach(() => { vi.restoreAllMocks() })
  afterEach(() => { vi.unstubAllGlobals() })
  it('decodes structured errors', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify({error:{message:'denied'}}), {status:403,headers:{'content-type':'application/json'}})))
    try {
      await api('/private')
      throw new Error('expected request to fail')
    } catch (error) {
      expect(error).toBeInstanceOf(ApiError)
      expect(error).toMatchObject({status:403,message:'denied'})
    }
  })
  it('returns json payloads', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify({status:'ok'}), {status:200,headers:{'content-type':'application/json'}})))
    await expect(api<{status:string}>('/health/live')).resolves.toEqual({status:'ok'})
  })
  it('downloads blobs with the UTF-8 content disposition filename', async () => {
    const fetchMock=vi.fn().mockResolvedValue(new Response('{"kind":"dice_keeper_library"}',{status:200,headers:{'content-type':'application/json','content-disposition':"attachment; filename*=UTF-8''DiceKeeper-%E8%B5%84%E6%96%99%E5%BA%93.json"}}))
    const createObjectURL=vi.fn().mockReturnValue('blob:library-export')
    const revokeObjectURL=vi.fn()
    const click=vi.spyOn(HTMLAnchorElement.prototype,'click').mockImplementation(()=>{})
    vi.stubGlobal('fetch',fetchMock)
    vi.stubGlobal('URL',{...URL,createObjectURL,revokeObjectURL})

    await expect(downloadApiFile('/library/export','fallback.json')).resolves.toBe('DiceKeeper-资料库.json')

    expect(fetchMock).toHaveBeenCalledWith('/api/v1/library/export',{credentials:'include'})
    expect(click).toHaveBeenCalledOnce()
    expect(createObjectURL).toHaveBeenCalledOnce()
    expect(createObjectURL.mock.calls[0][0]).toEqual(expect.objectContaining({
      size:30,
      type:'application/json',
    }))
    expect(revokeObjectURL).toHaveBeenCalledWith('blob:library-export')
  })
})
