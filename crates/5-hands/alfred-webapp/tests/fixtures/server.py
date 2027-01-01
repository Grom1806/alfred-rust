import http.server,sys,os,tempfile
root=os.path.join(os.path.dirname(__file__),sys.argv[1]);spa=sys.argv[1]=='shop'
class H(http.server.SimpleHTTPRequestHandler):
    def translate_path(self,p):
        p=p.split('?')[0]
        f=os.path.join(root,p.lstrip('/'))
        if spa and not os.path.isfile(f): f=os.path.join(root,'index.html')
        return f
    def end_headers(self):
        self.send_header('Cache-Control','no-store');super().end_headers()
    def log_message(self,fmt,*a):
        open(os.environ.get('LOG',os.path.join(tempfile.gettempdir(),'fixture.log')),'a').write(self.path+'\n')
http.server.ThreadingHTTPServer(('127.0.0.1',int(sys.argv[2])),H).serve_forever()
