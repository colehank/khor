"""Private per-process QA counter ABI; no production destinations or packet bodies."""
import os
from pathlib import Path
import struct

MAGIC=0x4b484f5253435031
WORDS=14


class TcpScope:
    def __init__(self,path,ports):
        ports=sorted(set(ports))
        assert 0<=len(ports)<=8 and all(type(port) is int and 0<port<=65535 for port in ports)
        self.path=Path(path)
        data=[MAGIC,1,len(ports),*ports,*([0]*(8-len(ports))),0,0,0]
        with self.path.open('xb') as output:output.write(struct.pack('<14Q',*data))
        self.path.chmod(0o600)

    def environment(self,library,base=None,udp_library=None,udp_gate=None):
        environment=dict(os.environ if base is None else base)
        for key in ('HTTP_PROXY','HTTPS_PROXY','ALL_PROXY','http_proxy','https_proxy','all_proxy','NO_PROXY','no_proxy','LD_PRELOAD'):
            environment.pop(key,None)
        environment.update(LD_PRELOAD=str(Path(library).resolve(strict=True)),KHOR_TEST_TCP_SCOPE=str(self.path))
        if udp_library is not None:
            assert udp_gate is not None
            environment['LD_PRELOAD']+=':'+str(Path(udp_library).resolve(strict=True))
            environment['KHOR_TEST_UDP_GATE']=str(udp_gate)
        return environment

    def counters(self):
        data=self.path.read_bytes()
        assert len(data)==WORDS*8
        words=struct.unpack('<14Q',data)
        assert words[0]==MAGIC and words[1]==1 and 0<=words[2]<=8
        return dict(allowed=words[11],denied=words[12],port80=words[13])
