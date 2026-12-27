# Börü OS Global Shell Integration (`börü` / `boru` + bash-completion)

if [ -r /etc/bash_completion.d/boru ]; then
  . /etc/bash_completion.d/boru
fi

boru() {
  /usr/local/bin/boru "$@"
}

börü() {
  /usr/local/bin/boru "$@"
}
