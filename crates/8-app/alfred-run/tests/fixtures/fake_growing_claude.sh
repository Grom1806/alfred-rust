#!/bin/sh
# Поддельный claude с большим разговором: в плане номер процесса и есть ли в реплике недавние ходы.
while IFS= read -r line; do
  case "$line" in
    *'"type":"user"'*)
      seen=new
      case "$line" in *'Недавний разговор'*'первая'*'pid'*) seen=carried ;; esac
      printf '%s\n' '{"type":"stream_event","event":{"type":"message_start","message":{"model":"fake","usage":{"input_tokens":1,"cache_read_input_tokens":50000}}}}'
      printf '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"say pid%s %s\\n"}}}\n' "$$" "$seen"
      printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"duration_ms":5,"num_turns":1,"result":"ok"}'
      ;;
  esac
done
