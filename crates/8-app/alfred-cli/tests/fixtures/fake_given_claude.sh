#!/bin/sh
# Поддельный claude для ответа по найденному: говорит только то, что в нём есть.
read -r line
case "$line" in
*Испания*) said='Победила Испания, example.org.' ;;
*) said='Ответа в найденном нет. NONE' ;;
esac
printf '{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"%s"}]}}\n' "$said"
printf '{"type":"result","subtype":"success","is_error":false,"result":"%s","usage":{"input_tokens":10,"output_tokens":5}}\n' "$said"
