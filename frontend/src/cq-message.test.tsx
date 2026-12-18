import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { CqMessage, parseCqMessage } from './cq-message'

describe('CQ chat message rendering',()=>{
  afterEach(cleanup)

  it('renders a trusted QQ image and preserves surrounding text',()=>{
    const content='前文 [CQ:image,file=sample.png,sub_type=0,url=https://gchat.qpic.cn/download?appid=1407&amp;fileid=abc&#44;def,spec=0] 后文'
    render(<p><CqMessage content={content}/></p>)

    expect(screen.getByText('前文',{exact:false})).toBeVisible()
    expect(screen.getByText('后文',{exact:false})).toBeVisible()
    expect(screen.getByRole('img',{name:'群聊图片'})).toHaveAttribute(
      'src',
      'https://gchat.qpic.cn/download?appid=1407&fileid=abc,def',
    )
    expect(screen.getByRole('img',{name:'群聊图片'})).toHaveAttribute('loading','lazy')
    expect(screen.getByRole('img',{name:'群聊图片'})).toHaveAttribute('referrerpolicy','no-referrer')
  })

  it('keeps unsafe and local CQ images as text',()=>{
    const values=[
      '[CQ:image,url=javascript:alert(1)]',
      '[CQ:image,url=data:image/png;base64&#44;AAAA]',
      '[CQ:image,url=file:///private/image.png]',
      '[CQ:image,url=http://gchat.qpic.cn/image.png]',
      '[CQ:image,url=https://example.com/image.png]',
      '[CQ:image,file=file:///private/image.png]',
    ]
    const content=values.join(' ')
    const {container}=render(<p><CqMessage content={content}/></p>)

    expect(screen.queryByRole('img')).not.toBeInTheDocument()
    expect(container).toHaveTextContent(content)
  })

  it('prefers a persisted chat attachment and falls back cleanly',()=>{
    const campaignId='018f0b52-5ff7-7b76-b96f-36db61668bad'
    const messageId='018f0b52-5ff7-7b76-b96f-36db61668bae'
    const mediaId='018f0b52-5ff7-7b76-b96f-36db61668baf'
    const qqUrl='https://gchat.qpic.cn/download?appid=1407&fileid=abc&rkey=fresh'
    render(<p><CqMessage
      content={`[CQ:image,file=sample.png,url=${qqUrl.replaceAll('&','&amp;')}]`}
      campaignId={campaignId}
      messageId={messageId}
      media={[{id:mediaId,source_file:'sample.png',content_type:'image/png'}]}
    /></p>)

    const image=screen.getByRole('img',{name:'群聊图片'})
    expect(image).toHaveAttribute(
      'src',
      `/api/v1/campaigns/${campaignId}/messages/${messageId}/media/${mediaId}`,
    )
    fireEvent.error(image)
    expect(image).toHaveAttribute('src',qqUrl)
    fireEvent.error(image)
    expect(screen.getByText('图片已失效或尚未缓存')).toBeVisible()
  })

  it('leaves unsupported CQ tags visible and handles plain messages',()=>{
    expect(parseCqMessage('普通消息')).toEqual([{kind:'text',value:'普通消息'}])
    expect(parseCqMessage('[CQ:at,qq=123]')).toEqual([{kind:'text',value:'[CQ:at,qq=123]'}])
  })
})
