# Börü OS Global Shell Integration (`börü` / `boru` + bash-completion + boru_ui PYTHONPATH)

if [ -d /usr/lib/boru-os ]; then
  case ":${PYTHONPATH:-}:" in
    *":/usr/lib/boru-os:"*) ;;
    *) export PYTHONPATH="/usr/lib/boru-os${PYTHONPATH:+:${PYTHONPATH}}" ;;
  esac
fi

if [ -r /etc/bash_completion.d/boru ]; then
  . /etc/bash_completion.d/boru
fi

boru() {
  /usr/local/bin/boru "$@"
}

börü() {
  /usr/local/bin/boru "$@"
}
